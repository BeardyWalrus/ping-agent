//! The tray application: Win32 UI via native-windows-gui, a background ping
//! thread, and the settings window.

use std::cell::RefCell;
use std::os::windows::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use chrono::Local;
use native_windows_gui as nwg;
use winapi::shared::windef::{HBITMAP, HICON, HWND};
use winapi::um::wingdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use winapi::um::winuser::{
    CreateIconIndirect, DestroyIcon, GetSystemMetrics, ModifyMenuW, PostMessageW,
    SetForegroundWindow, ICONINFO, MF_BYCOMMAND, MF_GRAYED, MF_STRING, SM_CXSMICON, WM_NULL,
};

use crate::autostart;
use crate::calls;
use crate::config::{Config, APP_NAME};
use crate::desk::{self, DeskMsg, DeskStatus};
use crate::history::{History, Row};
use crate::icon::{self, Image, Rgb};
use crate::ping::Pinger;
use crate::report;
use crate::schedule::{self, Day, LocalTime};
use crate::stats::{icon_text, outcome_label, PingOutcome, Stats};
use crate::toast;
use crate::tray::{self, TrayEvent, TrayIcon};
use crate::update::{self, UpdateMsg, UpdateStatus};
use crate::upload;

/// Number of recent results kept for the average / loss figures.
const HISTORY: usize = 60;

// Session lock notifications (wtsapi32), declared here rather than pulling
// in another winapi feature.
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 0x7;
const WTS_SESSION_UNLOCK: usize = 0x8;
const NOTIFY_FOR_THIS_SESSION: u32 = 0;

#[link(name = "wtsapi32")]
extern "system" {
    fn WTSRegisterSessionNotification(hwnd: HWND, flags: u32) -> i32;
    fn WTSUnRegisterSessionNotification(hwnd: HWND) -> i32;
}

enum Command {
    PingNow,
    ConfigChanged,
    Quit,
}

struct State {
    config: Config,
    stats: Stats,
    /// The HICON currently shown in the tray; destroyed when replaced.
    current_icon: HICON,
    shared_config: Arc<Mutex<Config>>,
    cmd_tx: Option<Sender<Command>>,
    result_rx: Option<Receiver<PingOutcome>>,
    worker: Option<JoinHandle<()>>,
    desk_tx: Option<Sender<DeskMsg>>,
    desk_status: Arc<Mutex<DeskStatus>>,
    /// A notice from the desk box for the UI thread to show, put here by the
    /// reporter thread.
    desk_pending: Arc<Mutex<Option<desk::DeskNotice>>>,
    /// The page the notification on screen opens when clicked, if any.
    balloon_link: Option<String>,
    update_tx: Option<Sender<UpdateMsg>>,
    update_status: Arc<Mutex<UpdateStatus>>,
    /// An update waits while the Settings window is open.
    settings_open: Arc<AtomicBool>,
    /// Running from the installer's folder, so updates can be installed.
    installed: bool,
}

impl Default for State {
    fn default() -> Self {
        let config = Config::default();
        State {
            shared_config: Arc::new(Mutex::new(config.clone())),
            config,
            stats: Stats::new(HISTORY),
            current_icon: std::ptr::null_mut(),
            cmd_tx: None,
            result_rx: None,
            worker: None,
            desk_tx: None,
            desk_status: Arc::new(Mutex::new(DeskStatus::Starting)),
            desk_pending: Arc::new(Mutex::new(None)),
            balloon_link: None,
            update_tx: None,
            update_status: Arc::new(Mutex::new(UpdateStatus::Waiting)),
            settings_open: Arc::new(AtomicBool::new(false)),
            installed: false,
        }
    }
}

#[derive(Default)]
pub struct App {
    window: nwg::MessageWindow,
    tray: RefCell<Option<TrayIcon>>,
    notice: nwg::Notice,
    desk_notice: nwg::Notice,
    update_notice: nwg::Notice,

    tray_menu: nwg::Menu,
    menu_status: nwg::MenuItem,
    menu_stats: nwg::MenuItem,
    menu_mode: nwg::MenuItem,
    menu_desk: nwg::MenuItem,
    menu_update: nwg::MenuItem,
    menu_sep1: nwg::MenuSeparator,
    menu_ping_now: nwg::MenuItem,
    menu_history: nwg::MenuItem,
    menu_settings: nwg::MenuItem,
    menu_sep2: nwg::MenuSeparator,
    menu_exit: nwg::MenuItem,

    settings: nwg::Window,
    host_label: nwg::Label,
    host_input: nwg::TextInput,
    interval_label: nwg::Label,
    interval_input: nwg::TextInput,
    timeout_label: nwg::Label,
    timeout_input: nwg::TextInput,
    warn_label: nwg::Label,
    warn_input: nwg::TextInput,
    bad_label: nwg::Label,
    bad_input: nwg::TextInput,
    schedule_check: nwg::CheckBox,
    hours_label: nwg::Label,
    start_input: nwg::TextInput,
    to_label: nwg::Label,
    end_input: nwg::TextInput,
    hours_hint: nwg::Label,
    day_checks: Vec<nwg::CheckBox>,
    idle_label: nwg::Label,
    idle_input: nwg::TextInput,
    history_label: nwg::Label,
    history_input: nwg::TextInput,
    desk_check: nwg::CheckBox,
    desk_url_label: nwg::Label,
    desk_url_input: nwg::TextInput,
    desk_token_label: nwg::Label,
    desk_token_input: nwg::TextInput,
    desk_notices_check: nwg::CheckBox,
    autostart_check: nwg::CheckBox,
    auto_update_check: nwg::CheckBox,
    path_label: nwg::Label,

    save_button: nwg::Button,
    cancel_button: nwg::Button,

    state: RefCell<State>,
}

pub struct Ui {
    inner: Rc<App>,
    handlers: RefCell<Vec<nwg::EventHandler>>,
    raw_handlers: RefCell<Vec<nwg::RawEventHandler>>,
}

impl Drop for Ui {
    fn drop(&mut self) {
        for h in self.raw_handlers.borrow_mut().drain(..) {
            let _ = nwg::unbind_raw_event_handler(&h);
        }
        for h in self.handlers.borrow_mut().drain(..) {
            nwg::unbind_event_handler(&h);
        }
    }
}

/// Raw handler ids below 0x10000 are reserved by native-windows-gui.
const TRAY_RAW_HANDLER_ID: usize = 0x1_0001;
const SESSION_RAW_HANDLER_ID: usize = 0x1_0002;

impl std::ops::Deref for Ui {
    type Target = App;
    fn deref(&self) -> &App {
        &self.inner
    }
}

/// Entry point: builds the UI, starts the worker thread, runs the message loop.
pub fn run() {
    // With no console window, a panic would otherwise vanish silently.
    std::panic::set_hook(Box::new(|info| {
        nwg::error_message("PingAgent stopped unexpectedly", &info.to_string());
    }));

    nwg::init().expect("Failed to initialise native-windows-gui");
    if let Err(e) = nwg::Font::set_global_family("Segoe UI") {
        eprintln!("could not set default font: {e}");
    }

    if already_running() {
        nwg::simple_message(
            APP_NAME,
            "PingAgent is already running. Look for it in the system tray.",
        );
        return;
    }

    // Lets desk notices show as toasts that stay until dismissed. If it
    // fails, they fall back to the tray balloon.
    if let Err(e) = toast::register_app_id() {
        eprintln!("could not register for toasts: {e}");
    }

    let (config, load_error) = match Config::load() {
        Ok(c) => (c, None),
        Err(e) => (Config::default(), Some(e)),
    };

    let app = App::default();
    app.state.borrow_mut().config = config.clone();
    *app.state.borrow_mut().shared_config.lock().unwrap() = config;
    app.state.borrow_mut().installed = match (std::env::current_exe(), dirs::data_local_dir()) {
        (Ok(exe), Some(local)) => update::is_installed_copy(&exe, &local),
        _ => false,
    };

    let ui = build_ui(app).expect("Failed to build the user interface");
    ui.start_worker();
    ui.start_desk();
    ui.start_uploader();
    ui.start_updater();
    ui.refresh();

    // The first start after an update says so.
    if let Some(dir) = Config::path().as_deref().and_then(std::path::Path::parent) {
        if let Some(build) = update::note_build(dir, update::own_build()) {
            ui.show_balloon(APP_NAME, &format!("Updated to build {build}"), None, false);
        }
    }

    if let Some(e) = load_error {
        nwg::error_message(
            APP_NAME,
            &format!("{e}\n\nPingAgent will use its default settings."),
        );
    }

    nwg::dispatch_thread_events();
    ui.shutdown();
}

/// Use a named mutex so a second launch does not create a second tray icon.
fn already_running() -> bool {
    use winapi::shared::winerror::ERROR_ALREADY_EXISTS;
    use winapi::um::errhandlingapi::GetLastError;
    use winapi::um::synchapi::CreateMutexW;
    let name: Vec<u16> = "Local\\PingAgent-single-instance\0"
        .encode_utf16()
        .collect();
    unsafe {
        // Intentionally leaked: the mutex must live as long as the process.
        let handle = CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr());
        !handle.is_null() && GetLastError() == ERROR_ALREADY_EXISTS
    }
}

fn build_ui(mut data: App) -> Result<Ui, nwg::NwgError> {
    use nwg::Event as E;

    // --- Tray -----------------------------------------------------------------
    nwg::MessageWindow::builder().build(&mut data.window)?;

    let placeholder = render_icon("...", icon::NEUTRAL);
    let hwnd = data
        .window
        .handle
        .hwnd()
        .ok_or_else(|| nwg::NwgError::initialization("message window has no handle"))?;
    let mut tray_icon = TrayIcon::new(hwnd);
    tray_icon
        .add(placeholder, "PingAgent: starting")
        .map_err(nwg::NwgError::initialization)?;
    *data.tray.borrow_mut() = Some(tray_icon);
    data.state.borrow_mut().current_icon = placeholder;

    nwg::Notice::builder()
        .parent(&data.window)
        .build(&mut data.notice)?;
    nwg::Notice::builder()
        .parent(&data.window)
        .build(&mut data.desk_notice)?;
    nwg::Notice::builder()
        .parent(&data.window)
        .build(&mut data.update_notice)?;

    nwg::Menu::builder()
        .popup(true)
        .parent(&data.window)
        .build(&mut data.tray_menu)?;
    nwg::MenuItem::builder()
        .text("PingAgent")
        .disabled(true)
        .parent(&data.tray_menu)
        .build(&mut data.menu_status)?;
    nwg::MenuItem::builder()
        .text("no data yet")
        .disabled(true)
        .parent(&data.tray_menu)
        .build(&mut data.menu_stats)?;
    nwg::MenuItem::builder()
        .text("pinging")
        .disabled(true)
        .parent(&data.tray_menu)
        .build(&mut data.menu_mode)?;
    nwg::MenuItem::builder()
        .text("Desk: off")
        .disabled(true)
        .parent(&data.tray_menu)
        .build(&mut data.menu_desk)?;
    nwg::MenuItem::builder()
        .text("Build")
        .disabled(true)
        .parent(&data.tray_menu)
        .build(&mut data.menu_update)?;
    nwg::MenuSeparator::builder()
        .parent(&data.tray_menu)
        .build(&mut data.menu_sep1)?;
    nwg::MenuItem::builder()
        .text("Ping &now")
        .parent(&data.tray_menu)
        .build(&mut data.menu_ping_now)?;
    nwg::MenuItem::builder()
        .text("&History...")
        .parent(&data.tray_menu)
        .build(&mut data.menu_history)?;
    nwg::MenuItem::builder()
        .text("&Settings...")
        .parent(&data.tray_menu)
        .build(&mut data.menu_settings)?;
    nwg::MenuSeparator::builder()
        .parent(&data.tray_menu)
        .build(&mut data.menu_sep2)?;
    nwg::MenuItem::builder()
        .text("E&xit")
        .parent(&data.tray_menu)
        .build(&mut data.menu_exit)?;

    // --- Settings window --------------------------------------------------------
    nwg::Window::builder()
        .flags(nwg::WindowFlags::WINDOW)
        .size((390, 708))
        .center(true)
        .title("PingAgent settings")
        .build(&mut data.settings)?;

    let rows: [(&str, &mut nwg::Label, &mut nwg::TextInput, bool); 5] = [
        (
            "Host name or IP address",
            &mut data.host_label,
            &mut data.host_input,
            false,
        ),
        (
            "Ping every (seconds)",
            &mut data.interval_label,
            &mut data.interval_input,
            true,
        ),
        (
            "Timeout (milliseconds)",
            &mut data.timeout_label,
            &mut data.timeout_input,
            true,
        ),
        (
            "Amber at or above (ms)",
            &mut data.warn_label,
            &mut data.warn_input,
            true,
        ),
        (
            "Red at or above (ms)",
            &mut data.bad_label,
            &mut data.bad_input,
            true,
        ),
    ];
    let mut y = 16;
    for (text, label, input, numeric) in rows {
        nwg::Label::builder()
            .text(text)
            .position((16, y + 3))
            .size((180, 22))
            .parent(&data.settings)
            .build(label)?;
        let mut flags = nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP;
        if numeric {
            flags |= nwg::TextInputFlags::NUMBER;
        }
        nwg::TextInput::builder()
            .position((200, y))
            .size((174, 26))
            .flags(flags)
            .parent(&data.settings)
            .build(input)?;
        y += 38;
    }

    // Schedule group.
    nwg::CheckBox::builder()
        .text("Use a schedule: ping faster during these hours")
        .position((16, y + 2))
        .size((358, 24))
        .parent(&data.settings)
        .build(&mut data.schedule_check)?;
    y += 34;

    nwg::Label::builder()
        .text("Active hours")
        .position((16, y + 3))
        .size((100, 22))
        .parent(&data.settings)
        .build(&mut data.hours_label)?;
    nwg::TextInput::builder()
        .position((120, y))
        .size((64, 26))
        .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP)
        .parent(&data.settings)
        .build(&mut data.start_input)?;
    nwg::Label::builder()
        .text("to")
        .position((190, y + 3))
        .size((22, 22))
        .h_align(nwg::HTextAlign::Center)
        .parent(&data.settings)
        .build(&mut data.to_label)?;
    nwg::TextInput::builder()
        .position((216, y))
        .size((64, 26))
        .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP)
        .parent(&data.settings)
        .build(&mut data.end_input)?;
    nwg::Label::builder()
        .text("24-hour, e.g. 08:00")
        .position((288, y + 3))
        .size((90, 22))
        .parent(&data.settings)
        .build(&mut data.hours_hint)?;
    y += 36;

    for (i, day) in Day::ALL.iter().enumerate() {
        let mut check = nwg::CheckBox::default();
        nwg::CheckBox::builder()
            .text(day.short_name())
            .position((16 + i as i32 * 51, y))
            .size((50, 24))
            .parent(&data.settings)
            .build(&mut check)?;
        data.day_checks.push(check);
    }
    y += 34;

    nwg::Label::builder()
        .text("Outside those hours, ping every (seconds)")
        .position((16, y + 3))
        .size((180, 22))
        .parent(&data.settings)
        .build(&mut data.idle_label)?;
    nwg::TextInput::builder()
        .position((200, y))
        .size((174, 26))
        .flags(
            nwg::TextInputFlags::VISIBLE
                | nwg::TextInputFlags::TAB_STOP
                | nwg::TextInputFlags::NUMBER,
        )
        .parent(&data.settings)
        .build(&mut data.idle_input)?;
    y += 38;

    nwg::Label::builder()
        .text("Keep history for (days, 0 = off)")
        .position((16, y + 3))
        .size((180, 22))
        .parent(&data.settings)
        .build(&mut data.history_label)?;
    nwg::TextInput::builder()
        .position((200, y))
        .size((174, 26))
        .flags(
            nwg::TextInputFlags::VISIBLE
                | nwg::TextInputFlags::TAB_STOP
                | nwg::TextInputFlags::NUMBER,
        )
        .parent(&data.settings)
        .build(&mut data.history_input)?;
    y += 42;

    // Desk box group: the PC's lock state, for the desk lamp.
    nwg::CheckBox::builder()
        .text("Tell the desk box when this PC is locked or in a call")
        .position((16, y + 2))
        .size((358, 24))
        .parent(&data.settings)
        .build(&mut data.desk_check)?;
    y += 34;
    nwg::Label::builder()
        .text("Desk box address")
        .position((16, y + 3))
        .size((180, 22))
        .parent(&data.settings)
        .build(&mut data.desk_url_label)?;
    nwg::TextInput::builder()
        .position((200, y))
        .size((174, 26))
        .placeholder_text(Some("http://192.168.86.20:3006"))
        .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP)
        .parent(&data.settings)
        .build(&mut data.desk_url_input)?;
    y += 38;
    nwg::Label::builder()
        .text("Desk token")
        .position((16, y + 3))
        .size((180, 22))
        .parent(&data.settings)
        .build(&mut data.desk_token_label)?;
    nwg::TextInput::builder()
        .position((200, y))
        .size((174, 26))
        .password(Some('\u{2022}'))
        .flags(nwg::TextInputFlags::VISIBLE | nwg::TextInputFlags::TAB_STOP)
        .parent(&data.settings)
        .build(&mut data.desk_token_input)?;
    y += 36;
    nwg::CheckBox::builder()
        .text("Show pop-ups from the desk box")
        .position((16, y + 2))
        .size((358, 24))
        .parent(&data.settings)
        .build(&mut data.desk_notices_check)?;
    y += 38;

    nwg::CheckBox::builder()
        .text("Start PingAgent when I sign in to Windows")
        .position((16, y + 2))
        .size((358, 24))
        .parent(&data.settings)
        .build(&mut data.autostart_check)?;
    y += 32;
    nwg::CheckBox::builder()
        .text("Install new builds automatically")
        .position((16, y + 2))
        .size((358, 24))
        .parent(&data.settings)
        .build(&mut data.auto_update_check)?;
    y += 36;

    let path_text = match Config::path() {
        Some(p) => format!("Settings file: {}", p.display()),
        None => String::from("Settings file: (unavailable)"),
    };
    nwg::Label::builder()
        .text(&path_text)
        .position((16, y))
        .size((358, 20))
        .flags(nwg::LabelFlags::VISIBLE | nwg::LabelFlags::ELIPSIS)
        .parent(&data.settings)
        .build(&mut data.path_label)?;
    y += 30;

    nwg::Button::builder()
        .text("Save")
        .position((206, y))
        .size((80, 30))
        .parent(&data.settings)
        .build(&mut data.save_button)?;
    nwg::Button::builder()
        .text("Cancel")
        .position((294, y))
        .size((80, 30))
        .parent(&data.settings)
        .build(&mut data.cancel_button)?;

    // --- Events -----------------------------------------------------------------
    let ui = Ui {
        inner: Rc::new(data),
        handlers: Default::default(),
        raw_handlers: Default::default(),
    };

    // Clicks on the tray icon arrive as a raw window message on the message window.
    let weak = Rc::downgrade(&ui.inner);
    let tray_raw = move |_hwnd, msg, wparam, lparam| {
        if msg != tray::CALLBACK_MESSAGE {
            return None;
        }
        if let Some(app) = weak.upgrade() {
            match tray::decode(wparam, lparam) {
                Some(TrayEvent::ContextMenu { x, y }) | Some(TrayEvent::Select { x, y }) => {
                    app.show_menu(x, y);
                }
                Some(TrayEvent::BalloonClick) => app.on_balloon_click(),
                None => {}
            }
        }
        Some(0)
    };
    ui.raw_handlers
        .borrow_mut()
        .push(nwg::bind_raw_event_handler(
            &ui.window.handle,
            TRAY_RAW_HANDLER_ID,
            tray_raw,
        )?);

    // Lock and unlock arrive as WM_WTSSESSION_CHANGE once registered.
    let weak = Rc::downgrade(&ui.inner);
    let session_raw = move |_hwnd, msg, wparam, _lparam| {
        if msg != WM_WTSSESSION_CHANGE {
            return None;
        }
        if let Some(app) = weak.upgrade() {
            match wparam {
                WTS_SESSION_LOCK => app.send_desk(DeskMsg::Locked(true)),
                WTS_SESSION_UNLOCK => app.send_desk(DeskMsg::Locked(false)),
                _ => {}
            }
        }
        Some(0)
    };
    ui.raw_handlers
        .borrow_mut()
        .push(nwg::bind_raw_event_handler(
            &ui.window.handle,
            SESSION_RAW_HANDLER_ID,
            session_raw,
        )?);
    unsafe { WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION) };

    let weak = Rc::downgrade(&ui.inner);
    let tray_events = move |evt, _data, handle: nwg::ControlHandle| {
        let Some(app) = weak.upgrade() else { return };
        match evt {
            E::OnNotice if handle == app.notice => app.on_results(),
            E::OnNotice if handle == app.desk_notice => {
                app.refresh_extras();
                app.show_desk_notice();
            }
            E::OnNotice if handle == app.update_notice => app.refresh_extras(),
            E::OnMenuItemSelected => {
                if handle == app.menu_ping_now {
                    app.send(Command::PingNow);
                } else if handle == app.menu_history {
                    app.show_history();
                } else if handle == app.menu_settings {
                    app.show_settings();
                } else if handle == app.menu_update {
                    app.on_update_clicked();
                } else if handle == app.menu_exit {
                    nwg::stop_thread_dispatch();
                }
            }
            _ => {}
        }
    };
    ui.handlers
        .borrow_mut()
        .push(nwg::full_bind_event_handler(&ui.window.handle, tray_events));

    let weak = Rc::downgrade(&ui.inner);
    let settings_events = move |evt, _data, handle: nwg::ControlHandle| {
        let Some(app) = weak.upgrade() else { return };
        if evt == E::OnButtonClick {
            if handle == app.save_button {
                app.save_settings();
            } else if handle == app.cancel_button {
                app.hide_settings();
            } else if handle == app.schedule_check {
                app.update_schedule_controls();
            } else if handle == app.desk_check {
                app.update_desk_controls();
            }
        }
        // OnWindowClose: nwg hides the window by default, which is what we want.
        if evt == E::OnWindowClose && handle == app.settings {
            app.state
                .borrow()
                .settings_open
                .store(false, Ordering::SeqCst);
        }
    };
    ui.handlers.borrow_mut().push(nwg::full_bind_event_handler(
        &ui.settings.handle,
        settings_events,
    ));

    Ok(ui)
}

impl App {
    fn send(&self, cmd: Command) {
        if let Some(tx) = &self.state.borrow().cmd_tx {
            let _ = tx.send(cmd);
        }
    }

    fn start_worker(&self) {
        let (cmd_tx, cmd_rx) = channel::<Command>();
        let (result_tx, result_rx) = channel::<PingOutcome>();
        let shared = self.state.borrow().shared_config.clone();
        let notice = self.notice.sender();
        let worker = std::thread::Builder::new()
            .name("ping".into())
            .spawn(move || worker_loop(shared, cmd_rx, result_tx, notice))
            .expect("failed to start the ping thread");
        let mut st = self.state.borrow_mut();
        st.cmd_tx = Some(cmd_tx);
        st.result_rx = Some(result_rx);
        st.worker = Some(worker);
    }

    fn send_desk(&self, msg: DeskMsg) {
        if let Some(tx) = &self.state.borrow().desk_tx {
            let _ = tx.send(msg);
        }
    }

    fn send_update(&self, msg: UpdateMsg) {
        if let Some(tx) = &self.state.borrow().update_tx {
            let _ = tx.send(msg);
        }
    }

    /// The thread that posts the lock state, and calls, to the desk box.
    fn start_desk(&self) {
        let (tx, rx) = channel::<DeskMsg>();
        let (shared, status, pending) = {
            let st = self.state.borrow();
            (
                st.shared_config.clone(),
                st.desk_status.clone(),
                st.desk_pending.clone(),
            )
        };
        let notice = self.desk_notice.sender();
        std::thread::Builder::new()
            .name("desk".into())
            .spawn(move || {
                desk::run_reporter(
                    shared,
                    rx,
                    status,
                    pending,
                    desk::HEARTBEAT,
                    calls::CHECK_EVERY,
                    desk::post,
                    |cfg| calls::detect(&cfg.desk_call_ignore),
                    move || notice.notice(),
                )
            })
            .expect("failed to start the desk thread");
        self.state.borrow_mut().desk_tx = Some(tx);
    }

    /// The thread that sends the ping history to the desk box.
    fn start_uploader(&self) {
        let Some(dir) = History::default_dir() else {
            return;
        };
        let shared = self.state.borrow().shared_config.clone();
        std::thread::Builder::new()
            .name("upload".into())
            .spawn(move || {
                upload::run_uploader(
                    shared,
                    History::new(dir),
                    upload::FIRST,
                    upload::EVERY,
                    crate::wifi::read,
                    upload::post,
                )
            })
            .expect("failed to start the upload thread");
    }

    /// The thread that checks GitHub for new builds.
    fn start_updater(&self) {
        let (tx, rx) = channel::<UpdateMsg>();
        let (shared, status, env) = {
            let st = self.state.borrow();
            let env = update::UpdateEnv {
                own: update::own_build(),
                installed: st.installed,
                temp_dir: std::env::temp_dir(),
                settings_open: st.settings_open.clone(),
                first: update::FIRST_CHECK,
                every: update::EVERY,
            };
            (st.shared_config.clone(), st.update_status.clone(), env)
        };
        let notice = self.update_notice.sender();
        std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                update::run_updater(
                    shared,
                    rx,
                    status,
                    env,
                    || update::fetch_release(update::RELEASES_API),
                    |release: &update::Release, dir: &std::path::Path| {
                        update::fetch_verified(release, dir, &update::is_allowed_download)
                    },
                    update::launch_setup,
                    move || notice.notice(),
                )
            })
            .expect("failed to start the update thread");
        self.state.borrow_mut().update_tx = Some(tx);
    }

    /// The menu's update line: install now, or open the releases page.
    fn on_update_clicked(&self) {
        let status = self.state.borrow().update_status.lock().unwrap().clone();
        match status {
            UpdateStatus::Available {
                can_install: true, ..
            } => self.send_update(UpdateMsg::InstallNow),
            UpdateStatus::Available {
                can_install: false, ..
            } => open_url(update::RELEASES_PAGE),
            UpdateStatus::Waiting | UpdateStatus::UpToDate | UpdateStatus::Failed(_) => {
                self.send_update(UpdateMsg::CheckNow)
            }
            _ => {}
        }
    }

    /// The desk and update lines of the tray menu.
    fn refresh_extras(&self) {
        let (desk_line, (update_line, clickable)) = {
            let st = self.state.borrow();
            let desk_line = st.desk_status.lock().unwrap().menu_line();
            let update_line = st
                .update_status
                .lock()
                .unwrap()
                .menu_item(update::own_build());
            (desk_line, update_line)
        };
        set_menu_item_text(&self.menu_desk, &desk_line, true);
        set_menu_item_text(&self.menu_update, &update_line, !clickable);
    }

    /// Put up the notice the desk thread left, if there is one and notices
    /// are still on. Silent, and a click opens its page on the box.
    fn show_desk_notice(&self) {
        let (pending, config) = {
            let st = self.state.borrow();
            let pending = st.desk_pending.lock().unwrap().take();
            (pending, st.config.clone())
        };
        let Some(notice) = pending else { return };
        if !config.desk_enabled || !config.desk_notices {
            return;
        }
        let link = desk::notice_link(&config.desk_url, notice.path.as_deref());
        // A toast that stays until dismissed; the plain balloon, which fades
        // by itself, only if Windows won't take the toast.
        if toast::show_desk(&notice.title, &notice.text, link.as_deref()).is_err() {
            self.show_balloon(&notice.title, &notice.text, link, true);
        }
    }

    /// Show a notification from the tray icon, remembering what a click on
    /// it should open (nothing when `link` is `None`).
    fn show_balloon(&self, title: &str, text: &str, link: Option<String>, silent: bool) {
        self.state.borrow_mut().balloon_link = link;
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.balloon(title, text, silent);
        }
    }

    fn on_balloon_click(&self) {
        let link = self.state.borrow().balloon_link.clone();
        if let Some(link) = link {
            open_url(&link);
        }
    }

    fn hide_settings(&self) {
        self.settings.set_visible(false);
        self.state
            .borrow()
            .settings_open
            .store(false, Ordering::SeqCst);
    }

    fn shutdown(&self) {
        if let Some(hwnd) = self.window.handle.hwnd() {
            unsafe { WTSUnRegisterSessionNotification(hwnd) };
        }
        self.send_desk(DeskMsg::Quit);
        self.send_update(UpdateMsg::Quit);
        self.send(Command::Quit);
        let worker = self.state.borrow_mut().worker.take();
        if let Some(w) = worker {
            // The worker wakes within one ping timeout; don't make exit feel slow.
            let deadline = Instant::now() + Duration::from_millis(1500);
            while !w.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // Remove the tray icon before destroying the HICON it was showing.
        self.tray.borrow_mut().take();
        let old = std::mem::replace(
            &mut self.state.borrow_mut().current_icon,
            std::ptr::null_mut(),
        );
        if !old.is_null() {
            unsafe { DestroyIcon(old) };
        }
    }

    /// Called on the UI thread whenever the worker has produced results.
    fn on_results(&self) {
        {
            let mut st = self.state.borrow_mut();
            let State {
                result_rx, stats, ..
            } = &mut *st;
            if let Some(rx) = result_rx {
                while let Ok(outcome) = rx.try_recv() {
                    stats.push(outcome);
                }
            }
        }
        self.refresh();
    }

    /// Redraw the tray icon, tooltip and menu from the current state.
    fn refresh(&self) {
        let (config, summary) = {
            let st = self.state.borrow();
            (st.config.clone(), st.stats.summary())
        };
        let last = summary.last.as_ref();

        let color = match last {
            None => icon::NEUTRAL,
            Some(PingOutcome::Reply(d)) => {
                let ms = d.as_millis() as u64;
                if ms >= config.bad_ms {
                    icon::BAD
                } else if ms >= config.warn_ms {
                    icon::WARN
                } else {
                    icon::GOOD
                }
            }
            Some(_) => icon::BAD,
        };

        let new_icon = render_icon(&icon_text(last), color);
        if !new_icon.is_null() {
            if let Some(tray) = self.tray.borrow().as_ref() {
                tray.set_icon(new_icon);
            }
            // The shell copies the icon, so the previous one can go now.
            let old = std::mem::replace(&mut self.state.borrow_mut().current_icon, new_icon);
            if !old.is_null() {
                unsafe { DestroyIcon(old) };
            }
        }

        let status = format!("{}: {}", config.host, outcome_label(last));
        let stats_line = match summary.avg_ms {
            Some(avg) => format!(
                "avg {:.0} ms, min {} ms, max {} ms, loss {:.0}% of {}",
                avg,
                summary.min_ms.unwrap_or(0),
                summary.max_ms.unwrap_or(0),
                summary.loss_pct,
                summary.samples
            ),
            None if summary.samples > 0 => {
                format!("no replies in the last {} pings", summary.samples)
            }
            None => "no data yet".to_string(),
        };

        let mut tip = format!("{status}\n{stats_line}");
        if tip.chars().count() > 127 {
            tip = tip.chars().take(126).collect::<String>() + "…";
        }
        if let Some(tray) = self.tray.borrow().as_ref() {
            tray.set_tip(&tip);
        }

        set_menu_item_text(&self.menu_status, &status, true);
        set_menu_item_text(&self.menu_stats, &stats_line, true);
        let mode_line = format!("Pinging {}", schedule::describe(&config, LocalTime::now()));
        set_menu_item_text(&self.menu_mode, &mode_line, true);
        self.refresh_extras();
    }

    fn show_menu(&self, x: i32, y: i32) {
        self.tray_menu.popup(x, y);
        // Classic tray-menu quirk: without this the menu can linger after the
        // user clicks elsewhere.
        if let Some(hwnd) = self.window.handle.hwnd() {
            unsafe { PostMessageW(hwnd, WM_NULL, 0, 0) };
        }
    }

    fn show_settings(&self) {
        let config = self.state.borrow().config.clone();
        self.host_input.set_text(&config.host);
        self.interval_input
            .set_text(&config.interval_secs.to_string());
        self.timeout_input.set_text(&config.timeout_ms.to_string());
        self.warn_input.set_text(&config.warn_ms.to_string());
        self.bad_input.set_text(&config.bad_ms.to_string());
        self.schedule_check
            .set_check_state(check_state(config.schedule_enabled));
        self.start_input.set_text(&config.active_start);
        self.end_input.set_text(&config.active_end);
        for (check, day) in self.day_checks.iter().zip(Day::ALL.iter()) {
            check.set_check_state(check_state(config.active_days.contains(day)));
        }
        self.idle_input
            .set_text(&config.idle_interval_secs.to_string());
        self.history_input
            .set_text(&config.history_days.to_string());
        self.update_schedule_controls();
        self.desk_check
            .set_check_state(check_state(config.desk_enabled));
        self.desk_url_input.set_text(&config.desk_url);
        self.desk_token_input.set_text(&config.desk_token);
        self.desk_notices_check
            .set_check_state(check_state(config.desk_notices));
        self.update_desk_controls();
        self.auto_update_check
            .set_check_state(check_state(config.auto_update));
        self.state
            .borrow()
            .settings_open
            .store(true, Ordering::SeqCst);
        self.autostart_check
            .set_check_state(if autostart::is_enabled() {
                nwg::CheckBoxState::Checked
            } else {
                nwg::CheckBoxState::Unchecked
            });
        self.settings.set_visible(true);
        if let Some(hwnd) = self.settings.handle.hwnd() {
            unsafe { SetForegroundWindow(hwnd) };
        }
        self.host_input.set_focus();
    }

    /// Build the HTML history page from the CSV log and open it in the browser.
    fn show_history(&self) {
        let config = self.state.borrow().config.clone();
        let Some(dir) = History::default_dir() else {
            nwg::error_message(
                APP_NAME,
                "No settings folder is available, so there is no history.",
            );
            return;
        };
        let history = History::new(dir.clone());
        let days = config.history_days.max(1) as i64;
        let since = Local::now() - chrono::Duration::days(days);
        let rows: Vec<Row> = history
            .load_since(since)
            .into_iter()
            .filter(|r| r.host == config.host)
            .collect();
        let html = report::build_html(&config, &rows, &dir.display().to_string(), Local::now());
        let path = dir.join("report.html");
        if let Err(e) = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, html)) {
            nwg::error_message(
                APP_NAME,
                &format!("Could not write {}: {e}", path.display()),
            );
            return;
        }
        open_in_browser(&path);
    }

    /// Grey out the schedule fields while the schedule checkbox is off.
    fn update_schedule_controls(&self) {
        let on = self.schedule_check.check_state() == nwg::CheckBoxState::Checked;
        self.start_input.set_enabled(on);
        self.end_input.set_enabled(on);
        self.idle_input.set_enabled(on);
        for check in &self.day_checks {
            check.set_enabled(on);
        }
    }

    /// Grey out the desk box fields while its checkbox is off.
    fn update_desk_controls(&self) {
        let on = self.desk_check.check_state() == nwg::CheckBoxState::Checked;
        self.desk_url_input.set_enabled(on);
        self.desk_token_input.set_enabled(on);
        self.desk_notices_check.set_enabled(on);
    }

    fn save_settings(&self) {
        let parse = |input: &nwg::TextInput, what: &str| -> Result<u64, String> {
            input
                .text()
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("{what} must be a whole number."))
        };
        let parsed = (|| -> Result<Config, String> {
            let active_days: Vec<Day> = self
                .day_checks
                .iter()
                .zip(Day::ALL.iter())
                .filter(|(check, _)| check.check_state() == nwg::CheckBoxState::Checked)
                .map(|(_, day)| *day)
                .collect();
            let cfg = Config {
                host: self.host_input.text().trim().to_string(),
                interval_secs: parse(&self.interval_input, "Ping interval")?,
                timeout_ms: parse(&self.timeout_input, "Timeout")?,
                warn_ms: parse(&self.warn_input, "Amber threshold")?,
                bad_ms: parse(&self.bad_input, "Red threshold")?,
                schedule_enabled: self.schedule_check.check_state() == nwg::CheckBoxState::Checked,
                active_start: self.start_input.text(),
                active_end: self.end_input.text(),
                active_days,
                idle_interval_secs: parse(&self.idle_input, "Outside-hours interval")?,
                history_days: parse(&self.history_input, "History days")?,
                desk_enabled: self.desk_check.check_state() == nwg::CheckBoxState::Checked,
                desk_url: self.desk_url_input.text(),
                desk_token: self.desk_token_input.text(),
                desk_notices: self.desk_notices_check.check_state() == nwg::CheckBoxState::Checked,
                auto_update: self.auto_update_check.check_state() == nwg::CheckBoxState::Checked,
                // Not in the Settings window: kept as they are in config.json.
                desk_pings: self.state.borrow().config.desk_pings,
                desk_calls: self.state.borrow().config.desk_calls,
                desk_call_ignore: self.state.borrow().config.desk_call_ignore.clone(),
            };
            cfg.validate()?;
            Ok(cfg.normalized())
        })();
        let config = match parsed {
            Ok(c) => c,
            Err(msg) => {
                nwg::modal_error_message(&self.settings, "PingAgent settings", &msg);
                return;
            }
        };

        let mut problems = Vec::new();
        if let Err(e) = config.save() {
            problems.push(format!("Settings were applied but could not be saved: {e}"));
        }

        let want_autostart = self.autostart_check.check_state() == nwg::CheckBoxState::Checked;
        if want_autostart != autostart::is_enabled() {
            if let Err(e) = autostart::set_enabled(want_autostart) {
                problems.push(format!(
                    "Could not change the start-with-Windows setting: {e}"
                ));
            }
        }

        let (host_changed, desk_changed, update_changed) = {
            let mut st = self.state.borrow_mut();
            let old = &st.config;
            let host_changed = old.host != config.host;
            let desk_changed = old.desk_enabled != config.desk_enabled
                || old.desk_url != config.desk_url
                || old.desk_token != config.desk_token;
            let update_changed = old.auto_update != config.auto_update;
            st.config = config.clone();
            *st.shared_config.lock().unwrap() = config;
            if host_changed {
                st.stats.clear();
            }
            (host_changed, desk_changed, update_changed)
        };
        self.send(Command::ConfigChanged);
        if desk_changed {
            self.send_desk(DeskMsg::ConfigChanged);
        }
        if update_changed {
            self.send_update(UpdateMsg::ConfigChanged);
        }
        if host_changed {
            self.refresh();
        }
        self.hide_settings();

        if !problems.is_empty() {
            nwg::error_message("PingAgent settings", &problems.join("\n\n"));
        }
    }
}

/// Background loop: ping, report, wait for the interval or a command.
fn worker_loop(
    shared: Arc<Mutex<Config>>,
    cmd_rx: Receiver<Command>,
    result_tx: Sender<PingOutcome>,
    notice: nwg::NoticeSender,
) {
    let mut pinger: Option<Pinger> = None;
    let history = History::default_dir().map(History::new);
    let mut last_prune: Option<chrono::NaiveDate> = None;
    loop {
        let cfg = shared.lock().unwrap().clone();

        if pinger.is_none() {
            match Pinger::new() {
                Ok(p) => pinger = Some(p),
                Err(e) => {
                    if result_tx.send(PingOutcome::Error(e)).is_err() {
                        return;
                    }
                    notice.notice();
                }
            }
        }
        if let Some(p) = &pinger {
            let outcome = p.ping(&cfg.host, Duration::from_millis(cfg.timeout_ms));
            if let (Some(h), true) = (&history, cfg.history_days > 0) {
                let now = Local::now();
                // Logging must never stop the pinging; a full disk just loses history.
                let _ = h.append(&Row {
                    at: now,
                    host: cfg.host.clone(),
                    outcome: outcome.clone(),
                });
                let today = now.date_naive();
                if last_prune != Some(today) {
                    h.prune(cfg.history_days, today);
                    last_prune = Some(today);
                }
            }
            if result_tx.send(outcome).is_err() {
                return;
            }
            notice.notice();
        }

        // Sleep until the next ping, unless a command arrives first. A config
        // change or "ping now" starts the next ping immediately. With a schedule,
        // never sleep past the next window boundary so the new rate kicks in on time.
        let now = LocalTime::now();
        let mut wait = schedule::interval_secs(&cfg, now);
        if let Some(until_change) = schedule::secs_until_change(&cfg, now) {
            wait = wait.min(until_change + 1);
        }
        match cmd_rx.recv_timeout(Duration::from_secs(wait.max(1))) {
            Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => return,
            Ok(Command::PingNow) | Ok(Command::ConfigChanged) | Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Size the shell wants for tray icons at the current DPI.
fn tray_icon_size() -> u32 {
    let n = unsafe { GetSystemMetrics(SM_CXSMICON) };
    (n.max(16) as u32).min(64)
}

fn render_icon(text: &str, color: Rgb) -> HICON {
    let img = icon::render(text, color, tray_icon_size());
    create_hicon(&img)
}

/// Turn an RGBA image into an HICON with a proper alpha channel.
fn create_hicon(img: &Image) -> HICON {
    let size = img.size as i32;
    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: size,
        biHeight: -size, // top-down
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let info = BITMAPINFO {
        bmiHeader: header,
        bmiColors: [unsafe { std::mem::zeroed() }],
    };

    unsafe {
        let mut bits: *mut winapi::ctypes::c_void = std::ptr::null_mut();
        let color: HBITMAP = CreateDIBSection(
            std::ptr::null_mut(),
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        let pixels = icon::to_premultiplied_bgra(img);
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let mask: HBITMAP = CreateBitmap(size, size, 1, 1, std::ptr::null());
        let mut info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: color,
        };
        let hicon = CreateIconIndirect(&mut info);
        if !mask.is_null() {
            DeleteObject(mask as _);
        }
        DeleteObject(color as _);
        hicon
    }
}

/// Open a file with its default application (the browser, for .html).
fn open_in_browser(path: &std::path::Path) {
    use winapi::um::shellapi::ShellExecuteW;
    use winapi::um::winuser::SW_SHOWNORMAL;
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Per the docs, values up to 32 are error codes.
    if (result as usize) <= 32 {
        nwg::error_message(
            APP_NAME,
            &format!(
                "Could not open {} in your browser (error {}).",
                path.display(),
                result as usize
            ),
        );
    }
}

/// Open a web address in the default browser.
fn open_url(url: &str) {
    use winapi::um::shellapi::ShellExecuteW;
    use winapi::um::winuser::SW_SHOWNORMAL;
    let op: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn check_state(on: bool) -> nwg::CheckBoxState {
    if on {
        nwg::CheckBoxState::Checked
    } else {
        nwg::CheckBoxState::Unchecked
    }
}

/// native-windows-gui has no `set_text` for menu items, so talk to Win32 directly.
fn set_menu_item_text(item: &nwg::MenuItem, text: &str, disabled: bool) {
    if let nwg::ControlHandle::MenuItem(parent, id) = item.handle {
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let mut flags = MF_BYCOMMAND | MF_STRING;
        if disabled {
            flags |= MF_GRAYED;
        }
        unsafe {
            ModifyMenuW(parent, id, flags, id as usize, wide.as_ptr());
        }
    }
}

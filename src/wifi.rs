//! Which Wi-Fi access point the PC is joined to, and how well it hears it,
//! read from Windows' own `netsh wlan show interfaces` once a minute and sent
//! with the ping history (`upload.rs`). The desk box's Network page then shows
//! the PC on its Wi-Fi unit next to the boards, and can tell when the PC and a
//! board drop out on the same unit (local-docker ADR 0221).
//!
//! A PC on a cable, or with Wi-Fi off, has no connected interface and sends
//! nothing. netsh gets a few seconds and is killed after that, so a hung netsh
//! can't hold up the uploads (18 Dec 2026: they stopped while the rest of the
//! app carried on).

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The access point and its signal, as the box's `wifi` object takes them.
#[derive(Debug, Clone, PartialEq)]
pub struct Wifi {
    /// The access point's address, lowercase `aa:bb:cc:dd:ee:ff`.
    pub bssid: String,
    /// Signal in dBm, from netsh's Rssi line, or from its Signal % where
    /// that's all it gives (dBm ≈ quality / 2 − 100, as Windows maps it).
    pub rssi: Option<i32>,
}

impl Wifi {
    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({"bssid": self.bssid, "rssi": self.rssi})
    }
}

fn is_bssid(s: &str) -> bool {
    let parts: Vec<&str> = s.split(':').collect();
    parts.len() == 6
        && parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The first connected interface in `netsh wlan show interfaces`' output.
/// Each interface is a block of `Key : value` lines starting with `Name`;
/// only one whose `State` is `connected` counts.
pub fn parse(text: &str) -> Option<Wifi> {
    let mut found = None;
    let mut block: Vec<(String, String)> = Vec::new();
    let mut finish = |block: &mut Vec<(String, String)>| {
        if found.is_none() {
            found = from_block(block);
        }
        block.clear();
    };
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        if key == "name" && !block.is_empty() {
            finish(&mut block);
        }
        block.push((key, value.trim().to_string()));
    }
    finish(&mut block);
    found
}

fn from_block(block: &[(String, String)]) -> Option<Wifi> {
    let get = |k: &str| {
        block
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.as_str())
    };
    if get("state")? != "connected" {
        return None;
    }
    // "BSSID" on most builds, "AP BSSID" on newer Windows 11.
    let bssid = block
        .iter()
        .find(|(k, v)| k.ends_with("bssid") && is_bssid(v))
        .map(|(_, v)| v.to_ascii_lowercase())?;
    let rssi = get("rssi")
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|v| (-120..0).contains(v))
        .or_else(|| {
            get("signal")
                .and_then(|v| v.trim_end_matches('%').trim().parse::<i32>().ok())
                .filter(|q| (0..=100).contains(q))
                .map(|q| q / 2 - 100)
        });
    Some(Wifi { bssid, rssi })
}

/// How long netsh gets. It answers in milliseconds; when the WLAN service is
/// stuck it can hang for good, and the upload round waits on it.
#[cfg_attr(not(windows), allow(dead_code))]
pub const NETSH_TIMEOUT: Duration = Duration::from_secs(5);

/// Run a command and return its output, or None if it doesn't finish within
/// `timeout` (it's killed then) or can't start. Output is read on its own
/// thread, so a full pipe can't hold the command up.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn output_within(mut cmd: Command, timeout: Duration) -> Option<Vec<u8>> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = stdout.read_to_end(&mut out);
        out
    });
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    reader.join().ok()
}

/// Run netsh with no console window and read its answer, giving up after
/// [`NETSH_TIMEOUT`].
#[cfg(windows)]
pub fn read() -> Option<Wifi> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut cmd = Command::new("netsh");
    cmd.args(["wlan", "show", "interfaces"])
        .creation_flags(CREATE_NO_WINDOW);
    let out = output_within(cmd, NETSH_TIMEOUT)?;
    parse(&String::from_utf8_lossy(&out))
}

#[cfg(not(windows))]
pub fn read() -> Option<Wifi> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONNECTED: &str = "
There is 1 interface on the system:

    Name                   : Wi-Fi
    Description            : Intel(R) Wi-Fi 6 AX201 160MHz
    GUID                   : 1b2c3d4e-0000-0000-0000-000000000000
    Physical address       : 4c:44:5b:00:11:22
    Interface type         : Primary
    State                  : connected
    SSID                   : Home
    AP BSSID               : 38:86:F7:FA:4D:AB
    Band                   : 5 GHz
    Channel                : 44
    Network type           : Infrastructure
    Radio type             : 802.11ac
    Authentication         : WPA2-Personal
    Receive rate (Mbps)    : 400
    Transmit rate (Mbps)   : 400
    Signal                 : 76%
    Rssi                   : -58
    Profile                : Home
";

    #[cfg(unix)]
    #[test]
    fn a_command_that_answers_gives_its_output() {
        let mut cmd = Command::new("echo");
        cmd.arg("hello");
        let out = output_within(cmd, Duration::from_secs(5)).unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim(), "hello");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_that_hangs_is_killed_at_the_timeout() {
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        let started = Instant::now();
        assert_eq!(output_within(cmd, Duration::from_millis(200)), None);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_command_that_cannot_start_gives_nothing() {
        let cmd = Command::new("no-such-command-pingagent-test");
        assert_eq!(output_within(cmd, Duration::from_secs(1)), None);
    }

    #[test]
    fn reads_the_access_point_and_rssi() {
        assert_eq!(
            parse(CONNECTED),
            Some(Wifi {
                bssid: "38:86:f7:fa:4d:ab".into(),
                rssi: Some(-58)
            })
        );
    }

    #[test]
    fn falls_back_to_the_signal_percentage() {
        let text = CONNECTED
            .replace("AP BSSID ", "BSSID    ")
            .replace("    Rssi                   : -58\n", "");
        let wifi = parse(&text).unwrap();
        assert_eq!(wifi.bssid, "38:86:f7:fa:4d:ab");
        assert_eq!(wifi.rssi, Some(-62));
    }

    #[test]
    fn a_disconnected_interface_sends_nothing() {
        assert_eq!(
            parse(&CONNECTED.replace(": connected", ": disconnected")),
            None
        );
        assert_eq!(
            parse("The Wireless AutoConfig Service (wlansvc) is not running."),
            None
        );
        assert_eq!(parse(""), None);
    }

    #[test]
    fn the_first_connected_of_two_interfaces() {
        let off = "    Name                   : Wi-Fi 2\n    State                  : disconnected\n    BSSID                  : 00:11:22:33:44:55\n";
        let text = format!("{off}{CONNECTED}");
        assert_eq!(parse(&text).unwrap().bssid, "38:86:f7:fa:4d:ab");
    }

    #[test]
    fn the_json_the_box_takes() {
        let wifi = parse(CONNECTED).unwrap();
        assert_eq!(
            wifi.json(),
            serde_json::json!({"bssid": "38:86:f7:fa:4d:ab", "rssi": -58})
        );
    }
}

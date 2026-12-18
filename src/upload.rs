//! The ping history, sent to the desk box (local-docker's
//! `POST /api/net/pings`), so its Network page can show the PC's pings next
//! to the box's own and say where a flaky link breaks.
//!
//! Once a minute, while desk reporting and `desk_pings` are on and history is
//! kept, the uploader sends the history rows the box doesn't have yet. It
//! learns where to carry on from by asking first: an empty batch gets back
//! `last`, the newest time the box holds for this PC and host. Rows go in
//! batches of [`CHUNK`]. Nothing older than [`LOOKBACK_DAYS`] is sent. A
//! failure isn't retried early: the next round asks again and carries on.
//! The box skips rows it already has, so sending one twice does no harm.
//!
//! Each post also carries the Wi-Fi access point the PC is on and its signal
//! (`wifi.rs`), read once a round, so the box's Network page shows which unit
//! the PC is joined to. A PC on a cable sends none.

use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone};

use crate::config::Config;
use crate::history::{History, Row};
use crate::stats::PingOutcome;
use crate::wifi::Wifi;

/// The first round, a little after start-up.
pub const FIRST: Duration = Duration::from_secs(20);
/// Then one round a minute.
pub const EVERY: Duration = Duration::from_secs(60);
/// Rows per post (the box takes up to 5000).
pub const CHUNK: usize = 2000;
/// How far back a first upload reaches.
pub const LOOKBACK_DAYS: i64 = 7;
/// A post of a full batch is about 60 KB.
pub const TIMEOUT: Duration = Duration::from_secs(10);
/// The box's reply is a short JSON object.
const MAX_REPLY_BYTES: u64 = 16 * 1024;

pub fn pings_url(base: &str) -> String {
    format!("{}/api/net/pings", base.trim_end_matches('/'))
}

/// One row as the box takes it: `[unix time, rtt ms or null, result]`.
pub fn sample(row: &Row) -> serde_json::Value {
    let at = row.at.timestamp();
    match &row.outcome {
        PingOutcome::Reply(rtt) => serde_json::json!([at, rtt.as_millis() as u64, "reply"]),
        PingOutcome::Timeout => serde_json::json!([at, null, "timeout"]),
        PingOutcome::Error(_) => serde_json::json!([at, null, "error"]),
    }
}

pub fn body(host: &str, rows: &[Row], wifi: Option<&Wifi>) -> String {
    let samples: Vec<serde_json::Value> = rows.iter().map(sample).collect();
    let mut value = serde_json::json!({"source": "pc", "host": host, "samples": samples});
    if let Some(wifi) = wifi {
        value["wifi"] = wifi.json();
    }
    value.to_string()
}

/// The `last` of the box's reply: the newest time it holds, whole seconds,
/// or None when it holds nothing yet. A reply without it is an error.
pub fn parse_last(reply: &str) -> Result<Option<i64>, String> {
    let value: serde_json::Value =
        serde_json::from_str(reply).map_err(|_| "reply isn't JSON".to_string())?;
    match value.get("last") {
        Some(serde_json::Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|t| t.is_finite() && *t > 0.0)
            .map(|t| Some(t.floor() as i64))
            .ok_or_else(|| "reply's last isn't a time".to_string()),
        None => Err("reply has no last".to_string()),
    }
}

/// Post one batch; the box's `last` on success.
pub fn post(base: &str, token: &str, body: &str) -> Result<Option<i64>, String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        .redirects(0)
        .build();
    let result = agent
        .post(&pings_url(base))
        .set("X-Desk-Token", token)
        .set("Content-Type", "application/json")
        .send_string(body);
    match result {
        Ok(response) => {
            let mut text = String::new();
            response
                .into_reader()
                .take(MAX_REPLY_BYTES)
                .read_to_string(&mut text)
                .map_err(|e| e.to_string())?;
            parse_last(&text)
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("box said {code}")),
        Err(ureq::Error::Transport(t)) => Err(t.to_string()),
    }
}

/// What the uploader knows between rounds: the host it was sending for and
/// the newest time the box holds for it.
#[derive(Debug, Default, PartialEq)]
pub struct Known(Option<(String, Option<i64>)>);

/// Whether this config sends the history at all.
pub fn wanted(cfg: &Config) -> bool {
    cfg.desk_enabled && !cfg.desk_url.is_empty() && cfg.desk_pings && cfg.history_days > 0
}

/// One round: ask where to carry on from if that isn't known, then send
/// what's newer. Returns how many rows went.
pub fn round(
    cfg: &Config,
    history: &History,
    now: DateTime<Local>,
    known: &mut Known,
    wifi: Option<&Wifi>,
    send: &impl Fn(&str, &str, &str) -> Result<Option<i64>, String>,
) -> usize {
    if !wanted(cfg) {
        known.0 = None;
        return 0;
    }
    let host = cfg.host.clone();
    let last = match &known.0 {
        Some((h, last)) if *h == host => *last,
        _ => match send(&cfg.desk_url, &cfg.desk_token, &body(&host, &[], wifi)) {
            Ok(last) => last,
            Err(_) => {
                known.0 = None;
                return 0;
            }
        },
    };
    known.0 = Some((host.clone(), last));
    let earliest = now - chrono::Duration::days(LOOKBACK_DAYS);
    let since = match last.and_then(|t| Local.timestamp_opt(t + 1, 0).single()) {
        Some(after) if after > earliest => after,
        _ => earliest,
    };
    let rows: Vec<Row> = history
        .load_since(since)
        .into_iter()
        .filter(|r| r.host == host && last.is_none_or(|t| r.at.timestamp() > t))
        .collect();
    let mut sent = 0;
    for batch in rows.chunks(CHUNK) {
        match send(&cfg.desk_url, &cfg.desk_token, &body(&host, batch, wifi)) {
            Ok(Some(newest)) => {
                known.0 = Some((host.clone(), Some(newest)));
                sent += batch.len();
            }
            // The box took the batch but holds nothing, or failed: ask again
            // next round.
            Ok(None) | Err(_) => {
                known.0 = None;
                return sent;
            }
        }
    }
    sent
}

/// The upload thread: a round every `every`, for as long as the app runs.
pub fn run_uploader(
    shared: Arc<Mutex<Config>>,
    history: History,
    first: Duration,
    every: Duration,
    read_wifi: impl Fn() -> Option<Wifi>,
    send: impl Fn(&str, &str, &str) -> Result<Option<i64>, String>,
) {
    std::thread::sleep(first);
    let mut known = Known::default();
    loop {
        guarded_round(&shared, &history, &mut known, &read_wifi, &send);
        std::thread::sleep(every);
    }
}

/// One round that can't end the thread: a panic in it is caught, the box is
/// asked afresh next round, and the uploads carry on. A poisoned config lock
/// is still read.
pub fn guarded_round(
    shared: &Arc<Mutex<Config>>,
    history: &History,
    known: &mut Known,
    read_wifi: &impl Fn() -> Option<Wifi>,
    send: &impl Fn(&str, &str, &str) -> Result<Option<i64>, String>,
) -> Option<usize> {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let cfg = shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        let wifi = if wanted(&cfg) { read_wifi() } else { None };
        round(&cfg, history, Local::now(), known, wifi.as_ref(), send)
    }));
    if outcome.is_err() {
        *known = Known::default();
    }
    outcome.ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::fake;
    use std::cell::RefCell;
    use std::fs;
    use std::time::Duration as StdDuration;

    fn temp_history(name: &str) -> History {
        let dir = std::env::temp_dir()
            .join(format!("ping-agent-upload-test-{}", std::process::id()))
            .join(name);
        let _ = fs::remove_dir_all(&dir);
        History::new(dir)
    }

    fn cfg() -> Config {
        Config {
            host: "192.168.86.1".into(),
            desk_enabled: true,
            desk_url: "http://box:3006".into(),
            desk_token: "tok".into(),
            ..Config::default()
        }
    }

    fn row(at: DateTime<Local>, host: &str, outcome: PingOutcome) -> Row {
        Row {
            at,
            host: host.into(),
            outcome,
        }
    }

    fn reply(ms: u64) -> PingOutcome {
        PingOutcome::Reply(StdDuration::from_millis(ms))
    }

    /// A fake box: records each body, answers with the newest time sent so
    /// far (or what `start` says it already held).
    struct FakeBox {
        bodies: RefCell<Vec<serde_json::Value>>,
        held: RefCell<Option<i64>>,
        fail_on: Option<usize>,
    }

    impl FakeBox {
        fn new(held: Option<i64>) -> FakeBox {
            FakeBox {
                bodies: RefCell::new(Vec::new()),
                held: RefCell::new(held),
                fail_on: None,
            }
        }

        fn send(&self, _base: &str, token: &str, body: &str) -> Result<Option<i64>, String> {
            assert_eq!(token, "tok");
            let value: serde_json::Value = serde_json::from_str(body).unwrap();
            self.bodies.borrow_mut().push(value.clone());
            if self.fail_on == Some(self.bodies.borrow().len()) {
                return Err("box not answering".into());
            }
            for s in value["samples"].as_array().unwrap() {
                let t = s[0].as_i64().unwrap();
                let mut held = self.held.borrow_mut();
                *held = Some(held.map_or(t, |h| h.max(t)));
            }
            Ok(*self.held.borrow())
        }

        fn sample_count(&self, i: usize) -> usize {
            self.bodies.borrow()[i]["samples"].as_array().unwrap().len()
        }
    }

    #[test]
    fn a_row_becomes_a_sample() {
        let at = Local.timestamp_opt(1_800_000_000, 0).unwrap();
        assert_eq!(
            sample(&row(at, "h", reply(12))),
            serde_json::json!([1_800_000_000, 12, "reply"])
        );
        assert_eq!(
            sample(&row(at, "h", PingOutcome::Timeout)),
            serde_json::json!([1_800_000_000, null, "timeout"])
        );
        assert_eq!(
            sample(&row(at, "h", PingOutcome::Error("no route".into()))),
            serde_json::json!([1_800_000_000, null, "error"])
        );
        let b: serde_json::Value = serde_json::from_str(&body("10.0.0.1", &[], None)).unwrap();
        assert_eq!(
            b,
            serde_json::json!({"source": "pc", "host": "10.0.0.1", "samples": []})
        );
        assert_eq!(
            pings_url("http://box:3006/"),
            "http://box:3006/api/net/pings"
        );
    }

    #[test]
    fn the_reply_says_where_to_carry_on() {
        assert_eq!(parse_last(r#"{"ok":true,"last":null}"#), Ok(None));
        assert_eq!(
            parse_last(r#"{"ok":true,"last":1800000000.0}"#),
            Ok(Some(1_800_000_000))
        );
        assert!(parse_last(r#"{"ok":true}"#).is_err());
        assert!(parse_last(r#"{"last":"soon"}"#).is_err());
        assert!(parse_last("<html>").is_err());
    }

    #[test]
    fn first_round_asks_then_sends_the_last_week_for_this_host() {
        let history = temp_history("first");
        let now = Local::now();
        let old = now - chrono::Duration::days(8);
        history.append(&row(old, "192.168.86.1", reply(5))).unwrap();
        for i in 0..5 {
            let at = now - chrono::Duration::minutes(10 - i);
            history.append(&row(at, "192.168.86.1", reply(5))).unwrap();
        }
        history
            .append(&row(now, "8.8.8.8", PingOutcome::Timeout))
            .unwrap();

        let fake = FakeBox::new(None);
        let mut known = Known::default();
        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 5);
        assert_eq!(fake.bodies.borrow().len(), 2);
        assert_eq!(fake.sample_count(0), 0, "first it asks");
        assert_eq!(fake.sample_count(1), 5, "then the week, this host only");

        // Next round: nothing new, so nothing is posted.
        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 0);
        assert_eq!(fake.bodies.borrow().len(), 2);

        // A new row goes on its own, with no question first.
        let later = now + chrono::Duration::seconds(5);
        history
            .append(&row(later, "192.168.86.1", reply(7)))
            .unwrap();
        let sent = round(&cfg(), &history, later, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 1);
        assert_eq!(fake.bodies.borrow().len(), 3);
    }

    #[test]
    fn carries_on_after_what_the_box_already_has() {
        let history = temp_history("carry-on");
        let now = Local::now();
        let times: Vec<_> = (0..4)
            .map(|i| now - chrono::Duration::minutes(4 - i))
            .collect();
        for at in &times {
            history.append(&row(*at, "192.168.86.1", reply(5))).unwrap();
        }
        let fake = FakeBox::new(Some(times[1].timestamp()));
        let mut known = Known::default();
        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 2);
        assert_eq!(fake.sample_count(1), 2);
    }

    #[test]
    fn big_histories_go_in_batches() {
        let history = temp_history("batches");
        let now = Local::now();
        for i in 0..(CHUNK as i64 + 10) {
            let at = now - chrono::Duration::seconds(CHUNK as i64 + 20 - i);
            history.append(&row(at, "192.168.86.1", reply(5))).unwrap();
        }
        let fake = FakeBox::new(None);
        let mut known = Known::default();
        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, CHUNK + 10);
        assert_eq!(fake.sample_count(1), CHUNK);
        assert_eq!(fake.sample_count(2), 10);
    }

    #[test]
    fn a_failure_asks_again_next_round() {
        let history = temp_history("failure");
        let now = Local::now();
        history
            .append(&row(
                now - chrono::Duration::minutes(1),
                "192.168.86.1",
                reply(5),
            ))
            .unwrap();
        let mut fake = FakeBox::new(None);
        fake.fail_on = Some(2);
        let mut known = Known::default();
        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 0);
        assert_eq!(known, Known::default());

        let sent = round(&cfg(), &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(sent, 1);
        assert_eq!(fake.sample_count(2), 0, "it asked again");
    }

    #[test]
    fn a_new_host_asks_again() {
        let history = temp_history("new-host");
        let now = Local::now();
        let fake = FakeBox::new(None);
        let mut known = Known(Some(("192.168.86.1".into(), Some(now.timestamp()))));
        let mut other = cfg();
        other.host = "10.0.0.1".into();
        round(&other, &history, now, &mut known, None, &|b, t, x| {
            fake.send(b, t, x)
        });
        assert_eq!(fake.bodies.borrow()[0]["host"], "10.0.0.1");
        assert_eq!(fake.sample_count(0), 0);
    }

    #[test]
    fn nothing_goes_unless_wanted() {
        let history = temp_history("off");
        let now = Local::now();
        history
            .append(&row(
                now - chrono::Duration::minutes(1),
                "192.168.86.1",
                reply(5),
            ))
            .unwrap();
        let fake = FakeBox::new(None);
        let send = |b: &str, t: &str, x: &str| fake.send(b, t, x);
        for off in [
            Config {
                desk_enabled: false,
                ..cfg()
            },
            Config {
                desk_url: String::new(),
                ..cfg()
            },
            Config {
                desk_pings: false,
                ..cfg()
            },
            Config {
                history_days: 0,
                ..cfg()
            },
        ] {
            let mut known = Known(Some(("192.168.86.1".into(), None)));
            assert_eq!(round(&off, &history, now, &mut known, None, &send), 0);
            assert_eq!(known, Known::default());
        }
        assert!(fake.bodies.borrow().is_empty());
        assert!(Config::default().desk_pings, "on unless turned off");
    }

    #[test]
    fn post_talks_to_a_real_server() {
        let (base, requests) = fake::serve(vec![
            fake::response(
                "200 OK",
                br#"{"ok":true,"stored":0,"skipped":0,"last":null}"#,
            ),
            fake::response("401 Unauthorized", br#"{"detail":"bad desk token"}"#),
        ]);
        assert_eq!(post(&base, "tok", &body("h", &[], None)), Ok(None));
        let req = requests.recv().unwrap();
        assert!(req.head.starts_with("POST /api/net/pings "));
        assert!(req.head.to_ascii_lowercase().contains("x-desk-token: tok"));
        let sent: serde_json::Value = serde_json::from_slice(&req.body).unwrap();
        assert_eq!(sent["source"], "pc");

        assert_eq!(
            post(&base, "wrong", &body("h", &[], None)),
            Err("box said 401".into())
        );
    }

    #[test]
    fn the_wifi_point_rides_on_every_post() {
        let history = temp_history("wifi");
        let now = Local::now();
        history
            .append(&row(
                now - chrono::Duration::seconds(30),
                "192.168.86.1",
                reply(4),
            ))
            .unwrap();
        let fake = FakeBox::new(None);
        let wifi = Wifi {
            bssid: "38:86:f7:fa:4d:ab".into(),
            rssi: Some(-58),
        };
        let mut known = Known::default();
        round(
            &cfg(),
            &history,
            now,
            &mut known,
            Some(&wifi),
            &|b, t, x| fake.send(b, t, x),
        );
        let bodies = fake.bodies.borrow();
        assert_eq!(bodies.len(), 2);
        for b in bodies.iter() {
            assert_eq!(
                b["wifi"],
                serde_json::json!({"bssid": "38:86:f7:fa:4d:ab", "rssi": -58})
            );
        }
        let none: serde_json::Value = serde_json::from_str(&body("h", &[], None)).unwrap();
        assert!(none.get("wifi").is_none());
    }

    #[test]
    fn a_panic_in_a_round_doesnt_stop_the_next_one() {
        let history = temp_history("panic");
        let now = Local::now();
        history
            .append(&row(
                now - chrono::Duration::seconds(30),
                "192.168.86.1",
                reply(4),
            ))
            .unwrap();
        let shared = Arc::new(Mutex::new(cfg()));
        let fake = FakeBox::new(None);
        let mut known = Known::default();
        let panics = std::cell::Cell::new(true);
        let read_wifi = || {
            if panics.replace(false) {
                panic!("netsh gave something odd");
            }
            None
        };
        let send = |b: &str, t: &str, x: &str| fake.send(b, t, x);
        assert_eq!(
            guarded_round(&shared, &history, &mut known, &read_wifi, &send),
            None
        );
        assert_eq!(known, Known::default());
        assert_eq!(
            guarded_round(&shared, &history, &mut known, &read_wifi, &send),
            Some(1)
        );
    }

    #[test]
    fn a_poisoned_config_lock_is_still_read() {
        let history = temp_history("poisoned");
        let shared = Arc::new(Mutex::new(cfg()));
        let poison = shared.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poison.lock().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert!(shared.is_poisoned());
        let fake = FakeBox::new(None);
        let mut known = Known::default();
        let send = |b: &str, t: &str, x: &str| fake.send(b, t, x);
        assert_eq!(
            guarded_round(&shared, &history, &mut known, &|| None, &send),
            Some(0)
        );
        assert_eq!(fake.bodies.borrow().len(), 1);
    }
}

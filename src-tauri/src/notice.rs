use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{fs, io::Read, path::PathBuf, sync::Mutex, time::Duration};

#[derive(Clone, Default, Deserialize, Serialize)]
pub struct Bulletin {
    checked: i64,
    failed: bool,
    event: Option<Event>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    time: DateTime<Utc>,
    valid_until: DateTime<Utc>,
    source_url: String,
    #[serde(default)]
    source_published_at: Option<DateTime<Utc>>,
    status: String,
    target_window_text: String,
}

static CURRENT: Mutex<Option<Bulletin>> = Mutex::new(None);

#[tauri::command]
pub fn reset_bulletin() -> Option<Bulletin> {
    CURRENT.lock().ok()?.clone()
}

fn due(last: i64, now: i64) -> bool {
    now < last || now.saturating_sub(last) >= 43_200
}

fn parse(html: &str) -> Result<Option<Event>, String> {
    // Decode the embedded Next.js payload without executing remote scripts.
    for chunk in html.split("self.__next_f.push([1,").skip(1) {
        let Some(Ok(payload)) = serde_json::Deserializer::from_str(chunk).into_iter::<String>().next() else { continue };
        let Some((_, tail)) = payload.split_once("\"nextReset\":") else { continue };
        let event = serde_json::Deserializer::from_str(tail).into_iter::<Option<Event>>()
            .next().ok_or("缺少预告字段")?.map_err(|e| e.to_string())?;
        if let Some(e) = &event {
            let id = e.source_url.strip_prefix("https://x.com/thsottiaux/status/").ok_or("来源未验证")?;
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || e.status != "scheduled" {
                return Err("未知公告状态".into());
            }
        }
        return Ok(event);
    }
    Err("无法识别公告页面".into())
}

fn fetch() -> Result<Option<Event>, String> {
    let response = reqwest::blocking::Client::builder().timeout(Duration::from_secs(18))
        .redirect(reqwest::redirect::Policy::limited(3)).build().map_err(|e| e.to_string())?
        .get("https://nextreset.org/zh/").send().and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?;
    let mut html = String::new();
    response.take(3_000_000).read_to_string(&mut html).map_err(|e| e.to_string())?;
    parse(&html)
}

pub fn start(path: PathBuf) {
    std::thread::spawn(move || {
        let mut data: Bulletin = fs::read(&path).ok().and_then(|raw| serde_json::from_slice(&raw).ok()).unwrap_or_default();
        if data.event.as_ref().is_some_and(|e| e.source_published_at.is_none()) {
            data.checked = 0;
        }
        if let Ok(mut slot) = CURRENT.lock() { *slot = Some(data.clone()); }
        loop {
            let now = Utc::now().timestamp();
            if due(data.checked, now) {
                match fetch() {
                    Ok(event) => { data.event = event; data.failed = false; }
                    Err(_) => data.failed = true,
                }
                data.checked = now;
                if let Ok(mut slot) = CURRENT.lock() { *slot = Some(data.clone()); }
                if let Some(parent) = path.parent() { let _ = fs::create_dir_all(parent); }
                if let Ok(raw) = serde_json::to_vec(&data) { let _ = fs::write(&path, raw); }
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguish_no_event_from_broken_page() {
        assert!(parse(r#"self.__next_f.push([1,"{\"nextReset\":null}"])"#).unwrap().is_none());
        assert!(parse("unexpected").is_err());
    }

    #[test]
    #[ignore = "live network"]
    fn live_notice() { println!("{}", serde_json::to_string(&fetch().unwrap()).unwrap()); }
    #[test]
    fn due_when_interval_reaches_half_day() {
        assert!(!due(1_000, 1_000 + 43_199));
        assert!(due(1_000, 1_000 + 43_200));
        assert!(due(1_000, 1_000 + 43_201));
    }
    #[test]
    fn due_when_clock_rolls_back() {
        assert!(due(1_000, 999));
        assert!(due(1_000, 0));
        assert!(!due(1_000, 1_000));
    }
}

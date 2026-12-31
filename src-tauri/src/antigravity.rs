use chrono::DateTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{fs, io::Read, time::Duration};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hub {
    pid: u32,
    http_port: u16,
    csrf_token: String,
}

#[derive(Serialize)]
pub struct Row {
    label: String,
    remaining: Option<f64>,
    reset: Option<String>,
}

fn parse(data: &Value) -> Result<Vec<Row>, String> {
    let groups = data.pointer("/response/groups").and_then(Value::as_array)
        .ok_or("Antigravity 未返回分组额度")?;
    let mut rows = Vec::new();
    for group in groups {
        let Some(name) = group["displayName"].as_str() else { continue };
        let family = match name.trim() {
            "Gemini Models" => "Gemini",
            "Claude and GPT models" => "Claude/GPT",
            "" => continue,
            other => other,
        };
        let Some(buckets) = group["buckets"].as_array() else { continue };
        for bucket in buckets {
            let window = match bucket["window"].as_str() {
                Some("weekly") => "每周",
                Some("5h") => "5 小时",
                _ => continue,
            };
            let remaining = bucket["remainingFraction"].as_f64().filter(|n| (0.0..=1.0).contains(n));
            let reset = bucket["resetTime"].as_str()
                .filter(|s| DateTime::parse_from_rfc3339(s).is_ok()).map(str::to_owned);
            rows.push(Row { label: format!("{family} · {window}"), remaining, reset });
        }
    }
    if rows.is_empty() { return Err("Antigravity 暂无可用的分组额度".into()); }
    Ok(rows)
}

#[cfg(windows)]
fn active_hub() -> Option<Hub> {
    use std::{os::windows::process::CommandExt, process::Command};
    use windows::{core::PWSTR, Win32::{Foundation::CloseHandle, System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION
    }}};
    let dir = dirs::home_dir()?.join(".gemini/antigravity/daemon");
    let netstat = std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32/netstat.exe");
    let tcp = Command::new(netstat).args(["-ano", "-p", "tcp"]).creation_flags(0x08000000).output().ok()?;
    let sockets = String::from_utf8_lossy(&tcp.stdout);
    let mut files: Vec<_> = fs::read_dir(dir).ok()?.flatten().collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.metadata().and_then(|m| m.modified()).ok()));
    for file in files {
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        if !name.starts_with("hub_") || !name.ends_with(".json") { continue; }
        let Some(hub) = fs::read(file.path()).ok().and_then(|s| serde_json::from_slice::<Hub>(&s).ok()) else { continue };
        let addr = format!("127.0.0.1:{}", hub.http_port);
        if hub.csrf_token.is_empty() || !sockets.lines().any(|line| {
            let cols: Vec<_> = line.split_whitespace().collect();
            cols.len() == 5 && cols[1] == addr && cols[2] == "0.0.0.0:0" && cols[4].parse() == Ok(hub.pid)
        }) { continue; }
        // Ignore stale descriptors and ports taken over by another process.
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, hub.pid) else { continue };
            let result = QueryFullProcessImageNameW(handle, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len);
            let _ = CloseHandle(handle);
            result.is_ok()
        };
        if ok && String::from_utf16_lossy(&buf[..len as usize]).to_lowercase()
            .ends_with(r"\antigravity\resources\bin\language_server.exe") { return Some(hub); }
    }
    None
}

#[cfg(not(windows))]
fn active_hub() -> Option<Hub> { None }

fn request(hub: &Hub, method: &str, body: &Value) -> Result<reqwest::blocking::Response, String> {
    let client = reqwest::blocking::Client::builder().no_proxy()
        .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(10))
        .build().map_err(|_| "无法创建本机连接")?;
    let url = format!("http://127.0.0.1:{}/exa.language_server_pb.LanguageServerService/{method}", hub.http_port);
    let response = client.post(url).header("x-codeium-csrf-token", &hub.csrf_token)
        .header("Connect-Protocol-Version", "1")
        .json(body)
        .send().map_err(|_| "Antigravity 本机服务未响应")?;
    if !response.status().is_success() { return Err(format!("Antigravity 查询失败 ({})", response.status())); }
    Ok(response)
}

fn read_quota() -> Result<Vec<Row>, String> {
    let hub = active_hub().ok_or("请启动 Antigravity 桌面端并登录")?;
    let response = request(&hub, "RetrieveUserQuotaSummary", &serde_json::json!({}))?;
    let data = serde_json::from_reader(response.take(4_000_000)).map_err(|_| "Antigravity 响应格式异常")?;
    parse(&data)
}

#[tauri::command]
pub async fn antigravity_quota(app: tauri::AppHandle) -> Result<Vec<Row>, String> {
    if !super::read_stored_settings(&app)?.antigravity_monitoring_enabled {
        return Err("监控已关闭".into());
    }
    let owner = app.clone();
    tauri::async_runtime::spawn_blocking(move || cached_days(&owner, chrono::Local::now().date_naive()));
    let result = tauri::async_runtime::spawn_blocking(read_quota).await.map_err(|_| "额度读取中断")?;
    if let Ok(rows) = &result {
        if let Ok(mut state) = REMINDERS.lock() {
            if super::read_stored_settings(&app)?.antigravity_monitoring_enabled {
                state.update(rows, chrono::Utc::now().timestamp());
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_weekly_and_five_hour_buckets_and_ignores_user_status() {

        let value = serde_json::json!({
            "response": {
                "userStatus": {
                    "buckets": [
                        {
                            "window": "weekly",
                            "remainingFraction": 0.01,
                            "resetTime": "2024-01-01T00:00:00Z"
                        },
                        {
                            "window": "5h",
                            "remainingFraction": 0.02,
                            "resetTime": "2024-01-01T00:05:00Z"
                        }
                    ]
                },
                "groups": [
                    {
                        "displayName": "Claude and GPT models",
                        "buckets": [
                            {
                                "window": "weekly",
                                "remainingFraction": 0.63,
                                "resetTime": "2025-01-06T00:00:00Z"
                            },
                            {
                                "window": "5h",
                                "remainingFraction": 0.25,
                                "resetTime": "2025-01-01T05:00:00Z"
                            }
                        ]
                    }
                ]
            }
        });

        let rows = parse(&value).expect("parse should succeed");

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "Claude/GPT · 每周");
        assert_eq!(rows[0].remaining, Some(0.63));
        assert!(rows[0].reset.is_some());
        assert_eq!(rows[1].label, "Claude/GPT · 5 小时");
        assert_eq!(rows[1].remaining, Some(0.25));
        assert!(rows[1].reset.is_some());
        assert!(rows.iter().all(|row| row.remaining != Some(0.01)));
        assert!(rows.iter().all(|row| row.remaining != Some(0.02)));
    }

    #[test]
    fn missing_remaining_fraction_is_none_not_full() {

        let value = serde_json::json!({
            "response": {
                "groups": [
                    {
                        "displayName": "Claude and GPT models",
                        "buckets": [
                            {
                                "window": "weekly",
                                "resetTime": "2025-01-06T00:00:00Z"
                            }
                        ]
                    }
                ]
            }
        });

        let rows = parse(&value).expect("parse should succeed");

        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label, "Claude/GPT · 每周");
        assert_eq!(rows[0].remaining, None);
        assert_ne!(rows[0].remaining, Some(1.0));
    }
    #[test]
    #[ignore = "requires a signed-in local Antigravity desktop"]
    fn live_quota() {
        let rows = read_quota().unwrap();
        assert!(rows.iter().any(|r| r.remaining.is_some() && r.reset.is_some()));
        println!("QUOTA{}", serde_json::to_string(&rows).unwrap());
    }
    #[test]
    fn summary_zero_and_invalid_fields() {
        let data = json!({"response":{"groups":[{"displayName":"Gemini Models","buckets":[
            {"window":"weekly","remainingFraction":0.0,"resetTime":"invalid"},
            {"window":"5h","remainingFraction":1.1,"resetTime":"2027-01-02T13:30:00Z"}
        ]}]}});
        let rows = parse(&data).unwrap();
        assert_eq!(rows[0].remaining, Some(0.0));
        assert_eq!(rows[0].reset, None);
        assert_eq!(rows[1].remaining, None);
        assert_eq!(rows[1].reset.as_deref(), Some("2027-01-02T13:30:00Z"));
        assert!(parse(&json!({"userStatus":{}})).is_err());
    }
}
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

struct Reminders {
    pending: BTreeMap<i64, BTreeSet<String>>,
    sent: i64,
}

static REMINDERS: Mutex<Reminders> = Mutex::new(Reminders {
    pending: BTreeMap::new(), sent: 0,
});

impl Reminders {
    fn update(&mut self, rows: &[Row], now: i64) {
        // Preserve just-due events if polling wins the race with the timer.
        self.pending.retain(|time, _| *time <= now);
        for row in rows {
            let Some(time) = row.reset.as_deref().and_then(|s| DateTime::parse_from_rfc3339(s).ok()) else { continue };
            let time = time.timestamp();
            if time <= now || time <= self.sent { continue; }
            let family = row.label.as_str();
            self.pending.entry(time).or_default().insert(family.to_owned());
        }
    }

    fn take_due(&mut self, now: i64) -> Option<String> {
        let mut names = BTreeSet::new();
        while self.pending.first_key_value().is_some_and(|(time, _)| *time <= now) {
            let (time, group) = self.pending.pop_first()?;
            self.sent = time;
            if now - time <= 900 { names.extend(group); }
        }
        if names.is_empty() { return None; }
        Some(names.into_iter().collect::<Vec<_>>().join("、"))
    }
}

fn toast(app_id: &str, body: &str) -> windows::core::Result<()> {
    use windows::{core::HSTRING, Data::Xml::Dom::XmlDocument, UI::Notifications::{ToastNotification, ToastNotificationManager}};
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(r#"<toast><visual><binding template="ToastGeneric"><text>Antigravity 额度提醒</text><text> </text></binding></visual></toast>"#))?;
    doc.GetElementsByTagName(&HSTRING::from("text"))?.Item(1)?.SetInnerText(&HSTRING::from(body))?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?;
    notifier.Show(&ToastNotification::CreateToastNotification(&doc)?)
}

pub fn start_reminders(app: tauri::AppHandle) {
    use tauri::Emitter;
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};
    std::thread::spawn(move || {
        // Dedicated WinRT apartment lives until the application exits.
        if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
            super::diagnostics::record("antigravity notification initialization failed");
            return;
        }
        loop {
            std::thread::sleep(Duration::from_secs(5));
            let names = REMINDERS.lock().ok().and_then(|mut s| s.take_due(chrono::Utc::now().timestamp()));
            if let Some(names) = names {
                let body = format!("{names} 已到预计重置时间，请查看最新剩余额度。");
                if let Err(e) = toast(&app.config().identifier, &body) {
                    super::diagnostics::record(&format!("antigravity notification failed {:?}", e.code()));
                }
                let _ = app.emit("antigravity-reset-due", body);
            }
        }
    });
}

#[cfg(test)]
mod reminder_tests {
    use super::*;
    fn row(label: &str, time: i64) -> Row {
        Row { label: label.into(), remaining: Some(0.1), reset: DateTime::from_timestamp(time, 0).map(|t| t.to_rfc3339()) }
    }
    #[test]
    fn group_once_and_keep_other_times() {
        let mut s = Reminders { pending: BTreeMap::new(), sent: 0 };
        let rows = [row("Gemini · 每周",100),row("Gemini · 每周",100),row("Orchestrator",100),row("Claude",110)];
        s.update(&rows, 90);
        assert_eq!(s.take_due(99), None);
        s.update(&rows, 100);
        assert_eq!(s.take_due(100).as_deref(),Some("Gemini · 每周、Orchestrator"));
        s.update(&rows, 101);
        assert_eq!(s.take_due(101),None);
        assert_eq!(s.take_due(110).as_deref(),Some("Claude"));
    }
    #[test]
    fn ignore_stale_and_rescheduled() {
        let mut s = Reminders { pending: BTreeMap::new(), sent: 0 };
        s.update(&[row("A",50)], 10);
        s.update(&[row("A",200)], 20);
        assert_eq!(s.take_due(50),None);
        assert_eq!(s.take_due(1200),None);
    }
}

#[cfg(test)]
#[test]
#[ignore = "sends one clearly marked test notification on an installed desktop"]
fn local_notification_smoke_test() {
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
    unsafe { RoInitialize(RO_INIT_MULTITHREADED).unwrap(); }
    let result = toast("net.local.codex-info", "通知测试 · 此消息不代表额度已重置。");
    unsafe { RoUninitialize(); }
    result.unwrap();
}

fn usage_total(usage: &Value) -> Option<u64> {
    let mut total = None;
    for key in ["inputTokens", "outputTokens", "cacheReadTokens", "cacheWriteTokens"] {
        if let Some(raw) = usage.get(key) {
            let n = raw.as_u64().or_else(|| raw.as_str()?.parse::<u64>().ok())?;
            total = Some(n.checked_add(total.unwrap_or(0))?);
        }
    }
    total
}

// Deserialize only usage metadata, discarding prompts and tool results.
#[derive(Deserialize)]
struct Steps { steps: Vec<Step> }
#[derive(Deserialize)]
struct Step { metadata: Option<Metadata> }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata { created_at: Option<String>, model_usage: Option<Value> }

pub(super) fn token_days(today: chrono::NaiveDate) -> Result<BTreeMap<String, u64>, String> {
    let hub = active_hub().ok_or("Antigravity 未运行")?;
    let response = request(&hub, "GetAllCascadeTrajectories", &serde_json::json!({"metadata":{"ideName":"antigravity"}}))?;
    let data: Value = serde_json::from_reader(response.take(8_000_000)).map_err(|_| "会话索引读取失败")?;
    let summaries = data["trajectorySummaries"].as_object().ok_or("无会话索引")?;
    let mut totals = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let start = today - chrono::Duration::days(6);
    let timer = std::time::Instant::now();
    for (id, summary) in summaries {
        if summary["lastModifiedTime"].as_str().and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|dt| dt.with_timezone(&chrono::Local).date_naive() < start) { continue; }
        if timer.elapsed().as_secs() >= 15 { return Err("读取超时".into()); }
        let response = request(&hub, "GetCascadeTrajectorySteps", &serde_json::json!({"cascadeId":id}))?;
        let batch: Steps = serde_json::from_reader(std::io::BufReader::new(response.take(64_000_000)))
            .map_err(|_| "用量记录读取失败")?;
        if summary["stepCount"].as_u64().is_some_and(|n| n > batch.steps.len() as u64) {
            return Err("用量记录不完整".into());
        }
        for meta in batch.steps.into_iter().filter_map(|step| step.metadata) {
            let Some(usage) = meta.model_usage else { continue };
            let Some(tokens) = usage_total(&usage) else { continue };
            let day = DateTime::parse_from_rfc3339(meta.created_at.as_deref().ok_or("缺少日期")?)
                .map_err(|_| "日期异常")?.with_timezone(&chrono::Local).date_naive();
            if day < start || day > today { continue; }
            if let Some(message) = usage["messageId"].as_str().filter(|s| !s.is_empty()) {
                if !seen.insert(message.to_owned()) { continue; }
            }
            *totals.entry(day.to_string()).or_insert(0) += tokens;
        }
    }
    Ok(totals)
}

#[cfg(test)]
mod token_tests {
    use super::*;
    use serde_json::json;
    #[test]
    #[ignore = "requires local Antigravity data"]
    fn live_days() {
        let totals = token_days(chrono::Local::now().date_naive()).unwrap();
        println!("AGDAYS {:?}", totals);
        assert!(!totals.is_empty());
    }
    #[test]
    fn usage_total_sums_fields_and_ignores_thinking() {
        let usage = json!({
            "inputTokens": 10,
            "outputTokens": "20",
            "cacheReadTokens": 5,
            "cacheWriteTokens": "7",
            "thinkingOutputTokens": 999
        });
        assert_eq!(usage_total(&usage), Some(42));
        assert_eq!(usage_total(&json!({ "inputTokens": 8 })), Some(8));
    }
    #[test]
    fn usage_total_returns_none_when_all_missing_or_any_invalid() {
        assert_eq!(usage_total(&json!({})), None);
        assert_eq!(usage_total(&json!({ "thinkingOutputTokens": 5 })), None);
        assert_eq!(
            usage_total(&json!({ "inputTokens": 1, "outputTokens": "oops" })),
            None
        );
        assert_eq!(usage_total(&json!({ "cacheReadTokens": true })), None);
    }
}

pub(super) fn clear_reminders() {
    if let Ok(mut state) = REMINDERS.lock() {
        state.pending.clear();
    }
}

type Days = BTreeMap<String, u64>;

fn merge_days(old: &mut Days, new: Days, today: chrono::NaiveDate) {
    old.extend(new);
    old.retain(|key, _| key.parse::<chrono::NaiveDate>().is_ok_and(|d|
        (0..7).contains(&(today - d).num_days())));
}

#[derive(Default, Serialize, Deserialize)]
struct TokenCache {
    days: Days,
    checked: String,
}

pub(super) fn cached_days(app: &tauri::AppHandle, today: chrono::NaiveDate) -> (Days, Option<String>) {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if !super::read_stored_settings(app).is_ok_and(|s| s.antigravity_monitoring_enabled) {
        return (Days::new(), None);
    }
    let Ok(path) = super::settings_path(app).map(|p| p.with_file_name("antigravity-tokens.json")) else {
        return (Days::new(), Some("无法访问缓存目录".into()));
    };
    let mut cache: TokenCache = fs::read(&path).ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    merge_days(&mut cache.days, Days::new(), today);
    let live = token_days(today);
    let fresh = match live {
        Ok(days) if !days.is_empty() => days,
        result => {
            let reason = result.err().unwrap_or_else(|| "未读取到新记录".into());
            let note = if cache.days.is_empty() {
                format!("{reason}，暂无近 7 天快照")
            } else {
                format!("{reason}，显示 {} 的快照", cache.checked)
            };
            return (cache.days, Some(note));
        }
    };
    let mixed = cache.days.keys().any(|k| !fresh.contains_key(k));
    merge_days(&mut cache.days, fresh, today);
    cache.checked = chrono::Local::now().format("%m/%d %H:%M").to_string();
    let tmp = path.with_extension("tmp");
    let saved = fs::write(&tmp, serde_json::to_vec(&cache).unwrap_or_default())
        .and_then(|_| fs::rename(&tmp, &path));
    let note = if saved.is_err() { Some("快照保存失败".into()) }
        else if mixed { Some("部分日期沿用本机快照".into()) } else { None };
    (cache.days, note)
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use chrono::NaiveDate;
    use std::collections::BTreeMap;

    fn day_key(d: NaiveDate) -> String {
        d.format("%Y-%m-%d").to_string()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn merge_days_keeps_window_overwrites_and_preserves_missing_days() {
        let today = date(2024, 3, 10); // 有效窗口：2024-03-04 ..= 2024-03-10

        let mut old = BTreeMap::from([
            (day_key(date(2024, 3, 3)), 100u64), // 窗外，应删除
            (day_key(date(2024, 3, 4)), 1),      // 新输入缺失，沿用旧值
            (day_key(date(2024, 3, 5)), 2),      // 新输入缺失，沿用旧值
            (day_key(date(2024, 3, 6)), 3),      // 同日覆盖，不累加
            (day_key(date(2024, 3, 10)), 10),    // 同日覆盖当天
        ]);

        let new = BTreeMap::from([
            (day_key(date(2024, 3, 2)), 77u64), // 窗外，应忽略
            (day_key(date(2024, 3, 6)), 30),    // 覆盖为 30，而非 3 + 30
            (day_key(date(2024, 3, 8)), 8),     // 窗口内新增日
            (day_key(date(2024, 3, 10)), 50),   // 覆盖为 50
        ]);

        merge_days(&mut old, new, today);

        let expected = BTreeMap::from([
            (day_key(date(2024, 3, 4)), 1u64),
            (day_key(date(2024, 3, 5)), 2),
            (day_key(date(2024, 3, 6)), 30),
            (day_key(date(2024, 3, 8)), 8),
            (day_key(date(2024, 3, 10)), 50),
        ]);
        assert_eq!(old, expected);
    }

    #[test]
    fn merge_days_handles_cross_year_and_empty_new_keeps_valid_days() {
        let today = date(2024, 1, 3); // 有效窗口：2023-12-28 ..= 2024-01-03

        let mut old = BTreeMap::from([
            (day_key(date(2023, 12, 27)), 1u64), // 窗外，应删除
            (day_key(date(2023, 12, 28)), 10),
            (day_key(date(2023, 12, 31)), 31),
            (day_key(date(2024, 1, 1)), 11),
            (day_key(date(2024, 1, 2)), 12),
        ]);

        let new = BTreeMap::from([
            (day_key(date(2023, 12, 27)), 99u64), // 窗外，应忽略
            (day_key(date(2023, 12, 31)), 88),    // 跨年同日覆盖
            (day_key(date(2024, 1, 3)), 13),      // 当天
        ]);

        merge_days(&mut old, new, today);

        let after_merge = BTreeMap::from([
            (day_key(date(2023, 12, 28)), 10u64),
            (day_key(date(2023, 12, 31)), 88),
            (day_key(date(2024, 1, 1)), 11),
            (day_key(date(2024, 1, 2)), 12),
            (day_key(date(2024, 1, 3)), 13),
        ]);
        assert_eq!(old, after_merge);

        // new 为空时，旧值中的有效日期应原样保留。
        merge_days(&mut old, BTreeMap::new(), today);
        assert_eq!(old, after_merge);
    }
}

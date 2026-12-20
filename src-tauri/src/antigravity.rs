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
    let models = data.pointer("/userStatus/cascadeModelConfigData/clientModelConfigs")
        .and_then(Value::as_array).ok_or("Antigravity 未返回模型额度")?;
    let rows: Vec<_> = models.iter().filter_map(|model| {
        let label = model["label"].as_str()?.trim();
        if label.is_empty() { return None; }
        let quota = model.get("quotaInfo")?;
        let remaining = quota["remainingFraction"].as_f64().filter(|n| (0.0..=1.0).contains(n));
        let reset = quota["resetTime"].as_str()
            .filter(|s| DateTime::parse_from_rfc3339(s).is_ok()).map(str::to_owned);
        Some(Row { label: label.to_owned(), remaining, reset })
    }).collect();
    if rows.is_empty() { return Err("Antigravity 暂无额度，请确认已登录".into()); }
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

fn read_quota() -> Result<Vec<Row>, String> {
    let hub = active_hub().ok_or("请启动 Antigravity 桌面端并登录")?;
    let client = reqwest::blocking::Client::builder().no_proxy()
        .redirect(reqwest::redirect::Policy::none()).timeout(Duration::from_secs(10))
        .build().map_err(|_| "无法创建本机连接")?;
    let url = format!("http://127.0.0.1:{}/exa.language_server_pb.LanguageServerService/GetUserStatus", hub.http_port);
    let response = client.post(url).header("x-codeium-csrf-token", hub.csrf_token)
        .header("Connect-Protocol-Version", "1")
        .json(&serde_json::json!({"metadata":{"ideName":"antigravity"}}))
        .send().map_err(|_| "Antigravity 本机服务未响应")?;
    if !response.status().is_success() { return Err(format!("Antigravity 查询失败 ({})", response.status())); }
    let data = serde_json::from_reader(response.take(4_000_000)).map_err(|_| "Antigravity 响应格式异常")?;
    parse(&data)
}

#[tauri::command]
pub async fn antigravity_quota() -> Result<Vec<Row>, String> {
    tauri::async_runtime::spawn_blocking(read_quota).await.map_err(|_| "额度读取中断")?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "requires a signed-in local Antigravity desktop"]
    fn live_quota() {
        let rows = read_quota().unwrap();
        assert!(rows.iter().any(|r| r.remaining.is_some() && r.reset.is_some()));
        println!("QUOTA{}", serde_json::to_string(&rows).unwrap());
    }
    #[test]
    fn parse_reads_configs_and_preserves_actual_zero_remaining() {
        let data = json!({
            "userStatus": {
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        {
                            "label": "Gemini",
                            "quotaInfo": {
                                "remainingFraction": 0.55,
                                "resetTime": "2027-01-02T13:30:00Z"
                            }
                        },
                        {
                            "label": "Gemini Zero",
                            "quotaInfo": {
                                "remainingFraction": 0.0,
                                "resetTime": "2027-01-02T14:30:00Z"
                            }
                        }
                    ]
                }
            }
        });

        let rows = parse(&data).expect("valid quota payload should parse");

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].remaining, Some(0.55));
        assert_eq!(rows[0].reset.as_deref(), Some("2027-01-02T13:30:00Z"));
        assert_eq!(rows[1].remaining, Some(0.0), "a real zero must not become None");
        assert_eq!(rows[1].reset.as_deref(), Some("2027-01-02T14:30:00Z"));
    }

    #[test]
    fn parse_rejects_invalid_time_and_keeps_reset_when_fraction_is_missing() {
        let invalid_time = json!({
            "userStatus": {
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        {
                            "label": "Gemini",
                            "quotaInfo": {
                                "remainingFraction": 0.55,
                                "resetTime": "not-a-valid-rfc3339-time"
                            }
                        }
                    ]
                }
            }
        });

        // Invalid input may be rejected with Err or have reset normalized to None,
        // but an invalid timestamp must never be returned as Row.reset.
        if let Ok(rows) = parse(&invalid_time) {
            assert_eq!(rows.len(), 1, "invalid time must not silently drop the config");
            assert_eq!(rows[0].remaining, Some(0.55));
            assert!(
                rows[0].reset.is_none(),
                "an invalid resetTime must not be retained"
            );
        }

        let missing_fraction = json!({
            "userStatus": {
                "cascadeModelConfigData": {
                    "clientModelConfigs": [
                        {
                            "label": "Gemini",
                            "quotaInfo": {
                                "resetTime": "2027-01-02T13:30:00Z"
                            }
                        }
                    ]
                }
            }
        });

        let rows = parse(&missing_fraction).expect("missing remainingFraction should still parse");

        assert_eq!(rows.len(), 1);
        assert!(
            rows[0].remaining.is_none(),
            "a missing fraction must not be filled with zero"
        );
        assert_eq!(rows[0].reset.as_deref(), Some("2027-01-02T13:30:00Z"));
    }
}

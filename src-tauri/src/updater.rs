use reqwest::blocking::Client;
use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, io::{Read, Write}, process::Command, sync::Mutex, time::Duration};

const API: &str = "https://api.github.com/repos/Alantedx/GPTWatching/releases/latest";
const RELEASES: &str = "https://github.com/Alantedx/GPTWatching/releases/download";
const CURRENT: &str = env!("CARGO_PKG_VERSION");
static INSTALL: Mutex<()> = Mutex::new(());

struct Update {
    version: String,
    name: String,
    digest: String,
    size: u64,
}

fn parse_release(data: &Value, current: &str) -> Result<Option<Update>, String> {
    if data["draft"] != false || data["prerelease"] != false {
        return Err("GitHub 未返回正式版".into());
    }
    let version = data["tag_name"].as_str().and_then(|s| s.strip_prefix('v'))
        .and_then(|s| Version::parse(s).ok()).ok_or("无法识别版本号")?;
    if !version.pre.is_empty() || !version.build.is_empty() ||
        version <= Version::parse(current).map_err(|_| "当前版本号无效")? {
        return Ok(None);
    }
    let name = format!("GPTWatching_{version}_x64-setup.exe");
    let asset = data["assets"].as_array().and_then(|a| a.iter().find(|a| a["name"] == name))
        .ok_or("新版暂缺 Windows x64 安装包")?;
    let digest = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("安装包缺少有效的 SHA-256 校验值")?.to_ascii_lowercase();
    let size = asset["size"].as_u64().filter(|s| (1..=104_857_600).contains(s))
        .ok_or("安装包大小异常")?;
    Ok(Some(Update { version: version.to_string(), name, digest, size }))
}

fn client() -> Result<Client, String> {
    Client::builder().https_only(true).user_agent(concat!("GPTWatching/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(180)).build().map_err(|_| "无法创建更新连接".into())
}

fn latest(client: &Client, current: &str) -> Result<Option<Update>, String> {
    let response = client.get(API).timeout(Duration::from_secs(18)).send()
        .map_err(|_| "无法连接 GitHub，请检查网络或代理")?;
    if !response.status().is_success() {
        return Err(format!("GitHub 查询失败 ({})，请稍后重试", response.status()));
    }
    let data = serde_json::from_reader(response.take(2_000_000)).map_err(|_| "GitHub 发布信息无效")?;
    parse_release(&data, current)
}

fn download(client: &Client, update: &Update) -> Result<Vec<u8>, String> {
    let url = format!("{RELEASES}/v{}/{}", update.version, update.name);
    let response = client.get(url).send().and_then(|r| r.error_for_status())
        .map_err(|_| "GitHub 安装包下载失败，请重试")?;
    let mut bytes = Vec::new();
    response.take(update.size + 1).read_to_end(&mut bytes).map_err(|_| "下载中断")?;
    if bytes.len() as u64 != update.size || format!("{:x}", Sha256::digest(&bytes)) != update.digest {
        return Err("安装包校验失败，已取消安装".into());
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn check_update() -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(latest(&client()?, CURRENT)?.map(|u| u.version)))
        .await.map_err(|_| "检查更新中断")?
}

#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, version: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let _guard = INSTALL.try_lock().map_err(|_| "正在安装更新")?;
        let client = client()?;
        let update = latest(&client, CURRENT)?.filter(|u| u.version == version)
            .ok_or("发布版本已变化，请重新检查")?;
        let bytes = download(&client, &update)?;
        let dir = dirs::data_local_dir().ok_or("无法定位下载目录")?.join("GPTWatching-Updates");
        fs::create_dir_all(&dir).map_err(|_| "无法创建下载目录")?;
        let path = dir.join(format!("{}-{}-{}", std::process::id(), chrono::Utc::now().timestamp_millis(), update.name));
        let mut file = fs::File::create_new(&path).map_err(|_| "无法创建安装包")?;
        file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|_| "安装包保存失败")?;
        drop(file);
        Command::new(path).args(["/P", "/UPDATE", "/R"]).spawn().map_err(|_| "无法启动安装程序")?;
        super::diagnostics::request_exit("update");
        app.exit(0);
        Ok(())
    }).await.map_err(|_| "安装任务中断")?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "downloads the public installer without executing it"]
    fn live_download() {
        let client = client().unwrap();
        let update = latest(&client, "0.0.0").unwrap().unwrap();
        assert!(!download(&client, &update).unwrap().is_empty());
        println!("Verified {}", update.version);
        assert!(latest(&client, &update.version).unwrap().is_none());
    }


#[test]
fn newer_release_returns_update_with_version_without_v_prefix() {
    let digest = format!("sha256:{}", "0123456789abcdef".repeat(4));
    let release = serde_json::json!({
        "tag_name": "v1.0.100",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "GPTWatching_1.0.100_x64-setup.exe",
                "size": 2048,
                "digest": digest,
                "browser_download_url": "https://example.invalid/GPTWatching_1.0.100_x64-setup.exe"
            }
        ]
    });

    let update = match parse_release(&release, "1.0.99") {
        Ok(Some(update)) => update,
        Ok(None) => panic!("expected an update for release v1.0.100"),
        Err(_) => panic!("expected an update for release v1.0.100, got an error"),
    };

    assert_eq!(update.version, "1.0.100");
}

#[test]
fn same_or_older_release_returns_none() {
    let digest = format!("sha256:{}", "0123456789abcdef".repeat(4));
    let release = serde_json::json!({
        "tag_name": "v1.0.100",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "GPTWatching_1.0.100_x64-setup.exe",
                "size": 2048,
                "digest": digest,
                "browser_download_url": "https://example.invalid/GPTWatching_1.0.100_x64-setup.exe"
            }
        ]
    });

    assert!(matches!(parse_release(&release, "1.0.100"), Ok(None)));
    assert!(matches!(parse_release(&release, "1.0.101"), Ok(None)));
}

#[test]
fn newer_release_without_digest_returns_error() {
    let release = serde_json::json!({
        "tag_name": "v1.0.100",
        "draft": false,
        "prerelease": false,
        "assets": [
            {
                "name": "GPTWatching_1.0.100_x64-setup.exe",
                "size": 2048,
                "browser_download_url": "https://example.invalid/GPTWatching_1.0.100_x64-setup.exe"
            }
        ]
    });

    assert!(matches!(parse_release(&release, "1.0.99"), Err(_)));
}
}

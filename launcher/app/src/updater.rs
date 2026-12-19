use super::*;
use std::path::Path;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO: &str = "alerthw/SandyPascal";
const RELEASES_API: &str = "https://api.github.com/repos/alerthw/SandyPascal/releases/latest";
const ALLOWED_PREFIX: &str = "https://github.com/alerthw/SandyPascal/releases/download/";

fn parse_ver(s: &str) -> (u64, u64, u64) {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let base = clean.split(['-', '+']).next().unwrap_or(clean);
    let mut it = base.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

pub fn check_latest() -> Result<Value, String> {
    let script = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $h = @{{ 'User-Agent' = 'SandyPascal-Launcher/{CURRENT_VERSION}'; 'Accept' = 'application/vnd.github+json' }}; \
         $r = Invoke-RestMethod -Uri '{RELEASES_API}' -Headers $h -TimeoutSec 12; \
         $r | ConvertTo-Json -Depth 5 -Compress"
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Не удалось проверить обновления: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "GitHub API недоступен".to_owned()
        } else {
            format!("Ошибка проверки обновлений: {err}")
        });
    }
    let data: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("Некорректный ответ GitHub API: {e}"))?;
    let tag = data["tag_name"].as_str().unwrap_or("").to_owned();
    let html_url = data["html_url"].as_str().unwrap_or("").to_owned();
    let notes = data["body"].as_str().unwrap_or("").to_owned();
    let asset_url = data["assets"]
        .as_array()
        .and_then(|arr| {
            arr.iter().find_map(|a| {
                let name = a["name"].as_str().unwrap_or("").to_ascii_lowercase();
                let url = a["browser_download_url"].as_str().unwrap_or("");
                if name.ends_with(".zip") && url.starts_with(ALLOWED_PREFIX) {
                    Some(json!({
                        "name": a["name"],
                        "url": url,
                        "size": a["size"]
                    }))
                } else {
                    None
                }
            })
        });
    let has_update = !tag.is_empty() && parse_ver(&tag) > parse_ver(CURRENT_VERSION);
    Ok(json!({
        "current": CURRENT_VERSION,
        "latest": tag,
        "has_update": has_update,
        "url": html_url,
        "notes": notes,
        "asset": asset_url,
        "repo": REPO
    }))
}

pub fn open_release(url: Option<&str>) -> Result<Value, String> {
    let target = url
        .filter(|u| u.starts_with("https://github.com/alerthw/SandyPascal/"))
        .unwrap_or("https://github.com/alerthw/SandyPascal/releases/latest");
    Command::new("explorer.exe")
        .arg(target)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true }))
}

fn find_payload_root(dir: &Path) -> Option<PathBuf> {
    if dir.join("SandyPascal.exe").is_file() || dir.join("runtime").is_dir() {
        return Some(dir.to_path_buf());
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() && (p.join("SandyPascal.exe").is_file() || p.join("runtime").is_dir()) {
            return Some(p);
        }
    }
    None
}

pub fn install_latest(paths: &Paths) -> Result<Value, String> {
    if !find_pids("vodka.exe").is_empty() {
        return Err("Сначала закройте игру (vodka.exe), чтобы установить обновление.".into());
    }
    let info = check_latest()?;
    if info["has_update"] != true {
        return Ok(json!({ "updated": false, "message": "У вас уже установлена последняя версия." }));
    }
    let asset = info
        .get("asset")
        .and_then(|v| v.as_object())
        .ok_or("В релизе не найден ZIP-архив для автообновления. Откройте страницу релиза вручную.")?;
    let url = asset["url"].as_str().unwrap_or("");
    if !url.starts_with(ALLOWED_PREFIX) {
        return Err("Недопустимый URL обновления.".into());
    }

    let upd_dir = paths.local_root.join("update");
    let zip_path = upd_dir.join("release.zip");
    let stage_dir = upd_dir.join("staging");
    let _ = fs::remove_dir_all(&upd_dir);
    fs::create_dir_all(&stage_dir).map_err(|e| e.to_string())?;

    let dl_script = format!(
        "[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing; \
         Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        url.replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        stage_dir.to_string_lossy().replace('\'', "''"),
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &dl_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Ошибка загрузки обновления: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Не удалось скачать/распаковать обновление: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let src_root = find_payload_root(&stage_dir)
        .ok_or("В архиве не найдены SandyPascal.exe или runtime.")?;
    let dst_root = paths.game_root.clone();
    let exe_path = dst_root.join("SandyPascal.exe");
    let cmd_path = upd_dir.join("apply-update.cmd");
    let pid = std::process::id();

    let cmd_body = format!(
        "@echo off\r\n\
         setlocal\r\n\
         :wait\r\n\
         tasklist /FI \"PID eq {pid}\" 2>NUL | find \"{pid}\" >NUL\r\n\
         if not errorlevel 1 (\r\n\
           timeout /t 1 /nobreak >NUL\r\n\
           goto wait\r\n\
         )\r\n\
         robocopy \"{src}\" \"{dst}\" /E /IS /IT /R:5 /W:1 /NP /NFL /NDL >NUL\r\n\
         if exist \"{exe}\" start \"\" \"{exe}\"\r\n",
        src = src_root.to_string_lossy(),
        dst = dst_root.to_string_lossy(),
        exe = exe_path.to_string_lossy(),
    );
    fs::write(&cmd_path, cmd_body).map_err(|e| e.to_string())?;

    Command::new("cmd.exe")
        .args(["/C", &cmd_path.to_string_lossy()])
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
        .map_err(|e| format!("Не удалось запустить установщик обновления: {e}"))?;

    Ok(json!({
        "updated": true,
        "restart": true,
        "version": info["latest"],
        "message": "Обновление скачано. Лаунчер перезапустится для установки."
    }))
}

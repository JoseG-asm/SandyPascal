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
        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         $h = @{{ 'User-Agent' = 'SandyPascal-Launcher/{CURRENT_VERSION}'; 'Accept' = 'application/vnd.github+json' }}; \
         $r = Invoke-RestMethod -Uri '{RELEASES_API}' -Headers $h -TimeoutSec 12; \
         $r | ConvertTo-Json -Depth 5 -Compress"
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ РїСЂРѕРІРµСЂРёС‚СЊ РѕР±РЅРѕРІР»РµРЅРёСЏ: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(if err.is_empty() {
            "GitHub API РЅРµРґРѕСЃС‚СѓРїРµРЅ".to_owned()
        } else {
            format!("РћС€РёР±РєР° РїСЂРѕРІРµСЂРєРё РѕР±РЅРѕРІР»РµРЅРёР№: {err}")
        });
    }
    let data: Value = serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("РќРµРєРѕСЂСЂРµРєС‚РЅС‹Р№ РѕС‚РІРµС‚ GitHub API: {e}"))?;
    let tag = data["tag_name"].as_str().unwrap_or("").to_owned();
    let html_url = data["html_url"].as_str().unwrap_or("").to_owned();
    let notes = data["body"].as_str().unwrap_or("").to_owned();
    let asset_url = data["assets"]
        .as_array()
        .and_then(|arr| {
            arr.iter().find_map(|a| {
                let name = a["name"].as_str().unwrap_or("").to_ascii_lowercase();
                let url = a["browser_download_url"].as_str().unwrap_or("");
                if name == format!("sandypascal-{}-win64.zip", tag.to_ascii_lowercase())
                    && url == format!("{ALLOWED_PREFIX}{tag}/{}", a["name"].as_str()?) {
                    Some(json!({
                        "name": a["name"],
                        "url": url,
                        "size": a["size"], "digest": a["digest"]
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
    let root = dir.join("SandyPascal");
    ["SandyPascal.exe", "runtime/vodka.exe", "runtime/D3D12/D3D12Core.dll",
     "runtime/SDL3.dll", "sp-probe.exe"].iter().all(|p| root.join(p).is_file())
        .then_some(root).filter(|p| p.join("runtime/shader-replace").is_dir())
}

pub fn install_latest(paths: &Paths) -> Result<Value, String> {
    if !find_pids("vodka.exe").is_empty() {
        return Err("РЎРЅР°С‡Р°Р»Р° Р·Р°РєСЂРѕР№С‚Рµ РёРіСЂСѓ (vodka.exe), С‡С‚РѕР±С‹ СѓСЃС‚Р°РЅРѕРІРёС‚СЊ РѕР±РЅРѕРІР»РµРЅРёРµ.".into());
    }
    let info = check_latest()?;
    if info["has_update"] != true {
        return Ok(json!({ "updated": false, "message": "РЈ РІР°СЃ СѓР¶Рµ СѓСЃС‚Р°РЅРѕРІР»РµРЅР° РїРѕСЃР»РµРґРЅСЏСЏ РІРµСЂСЃРёСЏ." }));
    }
    let asset = info
        .get("asset")
        .and_then(|v| v.as_object())
        .ok_or("Р’ СЂРµР»РёР·Рµ РЅРµ РЅР°Р№РґРµРЅ ZIP-Р°СЂС…РёРІ РґР»СЏ Р°РІС‚РѕРѕР±РЅРѕРІР»РµРЅРёСЏ. РћС‚РєСЂРѕР№С‚Рµ СЃС‚СЂР°РЅРёС†Сѓ СЂРµР»РёР·Р° РІСЂСѓС‡РЅСѓСЋ.")?;
    let url = asset["url"].as_str().unwrap_or("");
    if !url.starts_with(ALLOWED_PREFIX) {
        return Err("РќРµРґРѕРїСѓСЃС‚РёРјС‹Р№ URL РѕР±РЅРѕРІР»РµРЅРёСЏ.".into());
    }

    let digest = asset.get("digest").and_then(Value::as_str)
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("GitHub не вернул SHA-256 архива. Скачайте релиз вручную.")?;
    let upd_dir = paths.local_root.join("update").join(format!("{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let zip_path = upd_dir.join("release.zip");
    let stage_dir = upd_dir.join("staging");
    fs::create_dir_all(&stage_dir).map_err(|e| e.to_string())?;

    let dl_script = format!(
        "$ErrorActionPreference='Stop'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12; \
         Invoke-WebRequest -Uri '{}' -OutFile '{}' -UseBasicParsing; \
         if ((Get-FileHash -LiteralPath '{}' -Algorithm SHA256).Hash -ne '{digest}') {{ throw 'SHA256 mismatch' }}; \
         Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
        url.replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        zip_path.to_string_lossy().replace('\'', "''"),
        stage_dir.to_string_lossy().replace('\'', "''"),
    );
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &dl_script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("РћС€РёР±РєР° Р·Р°РіСЂСѓР·РєРё РѕР±РЅРѕРІР»РµРЅРёСЏ: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "РќРµ СѓРґР°Р»РѕСЃСЊ СЃРєР°С‡Р°С‚СЊ/СЂР°СЃРїР°РєРѕРІР°С‚СЊ РѕР±РЅРѕРІР»РµРЅРёРµ: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    let src_root = find_payload_root(&stage_dir)
        .ok_or("Р’ Р°СЂС…РёРІРµ РЅРµ РЅР°Р№РґРµРЅС‹ SandyPascal.exe РёР»Рё runtime.")?;
    let dst_root = paths.game_root.clone();
    // Pass paths via Unicode environment variables, never interpolated shell commands.
    let apply = r#"$ErrorActionPreference='Stop'
        Wait-Process -Id $env:SP_PARENT -ErrorAction SilentlyContinue
        if (Get-Process -Name vodka -ErrorAction SilentlyContinue) { exit 1 }
        & robocopy.exe $env:SP_SRC $env:SP_DEST /E /IS /IT /R:5 /W:1 /NP /NFL /NDL /XJ
        if ($LASTEXITCODE -ge 8) { exit 1 }
        Start-Process -FilePath (Join-Path $env:SP_DEST 'SandyPascal.exe') -WorkingDirectory $env:SP_DEST"#;
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", apply])
        .env("SP_PARENT", std::process::id().to_string())
        .env("SP_SRC", &src_root)
        .env("SP_DEST", &dst_root)
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
        .map_err(|e| format!("РќРµ СѓРґР°Р»РѕСЃСЊ Р·Р°РїСѓСЃС‚РёС‚СЊ СѓСЃС‚Р°РЅРѕРІС‰РёРє РѕР±РЅРѕРІР»РµРЅРёСЏ: {e}"))?;

    Ok(json!({
        "updated": true,
        "restart": true,
        "version": info["latest"],
        "message": "РћР±РЅРѕРІР»РµРЅРёРµ СЃРєР°С‡Р°РЅРѕ. Р›Р°СѓРЅС‡РµСЂ РїРµСЂРµР·Р°РїСѓСЃС‚РёС‚СЃСЏ РґР»СЏ СѓСЃС‚Р°РЅРѕРІРєРё."
    }))
}

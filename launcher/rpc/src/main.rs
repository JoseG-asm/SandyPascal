#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[path="../../scene.rs"] mod scene;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fs;

use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_GENERIC_WRITE, OPEN_EXISTING,
    ReadFile, WriteFile,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::CreateMutexW;

const DEFAULT_CLIENT_ID: &str = "";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
struct RpcConfig {
    enabled: bool,
    client_id: String,
    large_image: String,
    small_image: String,
    character_mode: String, // "auto" | "jason" | "lucia" | "both"
    location_mode: String,  // "auto" | district name
    show_mission: bool,
    show_location: bool,
    show_perf: bool,
    show_elapsed: bool,
    keep_when_idle: bool,
}

impl Default for RpcConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            client_id: DEFAULT_CLIENT_ID.to_owned(),
            large_image: "sandypascal_logo".to_owned(),
            small_image: String::new(),
            character_mode: "auto".to_owned(),
            location_mode: "auto".to_owned(),
            show_mission: true,
            show_location: true,
            show_perf: true,
            show_elapsed: true,
            keep_when_idle: false,
        }
    }
}

#[derive(Serialize)]
struct TelemetrySnapshot {
    game_running: bool,
    stage: String,
    character: String,
    location: String,
    mission: Option<String>,
    native_fps: Option<f32>,
    display_fps: Option<f32>,
    draws: Option<u32>,
    resolution: Option<String>,
    upscaler: Option<String>,
    details: String,
    state: String,
    large_text: String,
}

fn data_root() -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    local.join("SandyPascalEdition")
}

fn config_path() -> PathBuf {
    data_root().join("rpc-config.json")
}

fn load_config() -> RpcConfig {
    let path = config_path();
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<RpcConfig>(&s).ok())
        .unwrap_or_default()
}

fn find_process_pid(exe_name: &str) -> Option<u32> {
    let target = exe_name.to_ascii_lowercase();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                if name == target {
                    found = Some(entry.th32ProcessID);
                    break;
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        found
    }
}

fn collect_telemetry(cfg:&RpcConfig)->TelemetrySnapshot {
    let owned=std::fs::read_to_string(data_root().join("session.json")).ok().and_then(|v|v.parse::<u32>().ok());
    let pid=find_process_pid("vodka.exe").filter(|id|Some(*id)==owned);
    let file=data_root().join("status.json");
    let mut v:Value=fs::metadata(&file).ok().and_then(|m|m.modified().ok())
        .and_then(|t|t.elapsed().ok()).filter(|t| t.as_secs()<5)
        .and_then(|_|fs::read(&file).ok()).and_then(|b|serde_json::from_slice::<Value>(&b).ok())
        .filter(|v|pid.is_some() && v["pid"].as_u64()==pid.map(u64::from)&&v["schema"]==1).unwrap_or_default();
    scene::merge(&mut v,&data_root());
    let stage=v["stage"].as_str().unwrap_or(if pid.is_some(){"Запуск"}else{"Лаунчер"}).to_string();
    let display_fps=v["display_fps"].as_f64().map(|n|n as f32);
    let character=v["character"].as_str().unwrap_or_default().to_owned();
    let mission=v["mission"].as_str().filter(|_|cfg.show_mission).map(str::to_owned);
    let location=v["location"].as_str().filter(|_|cfg.show_location).unwrap_or_default().to_owned();
    let details=[stage.as_str(),character.as_str(),mission.as_deref().unwrap_or(""),location.as_str()].into_iter().filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" · ");
    let details=details.chars().take(127).collect();
    let state=if cfg.show_perf {display_fps.map(|f|format!("{f:.0} FPS"))}else{None}.unwrap_or_else(||"SandyPascal".into());
    TelemetrySnapshot {game_running:pid.is_some(),stage,character,location,mission,
        native_fps:v["native_fps"].as_f64().map(|n|n as f32),display_fps,draws:None,resolution:None,upscaler:None,details,state,large_text:"SandyPascal".into()}
}

struct DiscordIpc {
    handle: HANDLE,
    pipe_name: String,
    nonce: u64,
}

impl DiscordIpc {
    fn connect(client_id: &str) -> Result<Self, String> {
        let id = client_id.trim();
        let id = if id.is_empty() { DEFAULT_CLIENT_ID } else { id };
        for i in 0..10 {
            let pipe_name = format!(r"\\.\pipe\discord-ipc-{i}");
            let wide: Vec<u16> = pipe_name.encode_utf16().chain(std::iter::once(0)).collect();
            let handle = unsafe {
                CreateFileW(
                    wide.as_ptr(),
                    FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    std::ptr::null_mut(),
                )
            };
            if handle != INVALID_HANDLE_VALUE && !handle.is_null() {
                let mut ipc = Self {
                    handle,
                    pipe_name,
                    nonce: 1,
                };
                let handshake = json!({ "v": 1, "client_id": id });
                if ipc.send_frame(0, &handshake).is_ok() && ipc.read_frame().is_ok() {
                    return Ok(ipc);
                }
            }
        }
        Err("Discord не запущен или IPC-канал недоступен".to_owned())
    }

    fn send_frame(&mut self, opcode: u32, payload: &Value) -> Result<(), String> {
        let body = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
        let mut frame = Vec::with_capacity(8 + body.len());
        frame.extend_from_slice(&opcode.to_le_bytes());
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.handle,
                frame.as_ptr(),
                frame.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written as usize != frame.len() {
            return Err("write failed".to_owned());
        }
        Ok(())
    }

    fn read_frame(&mut self) -> Result<(u32, Value), String> {
        let mut hdr = [0u8; 8];
        self.read_exact(&mut hdr)?;
        let op = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let len = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]) as usize;
        if len > 256 * 1024 {
            return Err("oversized discord frame".to_owned());
        }
        let mut body = vec![0u8; len];
        if len > 0 {
            self.read_exact(&mut body)?;
        }
        let val = serde_json::from_slice(&body).unwrap_or(Value::Null);
        Ok((op, val))
    }

    fn read_exact(&mut self, mut buf: &mut [u8]) -> Result<(), String> {
        while !buf.is_empty() {
            let mut got = 0u32;
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    &mut got,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 || got == 0 {
                return Err("read failed".to_owned());
            }
            buf = &mut buf[got as usize..];
        }
        Ok(())
    }

    fn set_activity(
        &mut self,
        snap: &TelemetrySnapshot,
        cfg: &RpcConfig,
        start_ts: u64,
    ) -> Result<(), String> {
        self.nonce += 1;
        let mut assets = serde_json::Map::new();
        if !cfg.large_image.trim().is_empty() {
            assets.insert("large_image".into(), json!(cfg.large_image.trim()));
        }
        assets.insert("large_text".into(), json!(snap.large_text));
        if !cfg.small_image.trim().is_empty() {
            assets.insert("small_image".into(), json!(cfg.small_image.trim()));
            assets.insert("small_text".into(), json!(snap.character));
        }

        let mut activity = json!({
            "details": truncate(&snap.details, 128),
            "state": truncate(&snap.state, 128),
            "assets": Value::Object(assets),
            "instance": false,
        });
        if cfg.show_elapsed {
            activity["timestamps"] = json!({ "start": start_ts });
        }

        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": activity,
            },
            "nonce": format!("sp-{}", self.nonce),
        });
        self.send_frame(1, &payload)?;
        let _ = self.read_frame()?;
        Ok(())
    }

    fn clear_activity(&mut self) {
        self.nonce += 1;
        let payload = json!({
            "cmd": "SET_ACTIVITY",
            "args": {
                "pid": std::process::id(),
                "activity": Value::Null,
            },
            "nonce": format!("sp-clear-{}", self.nonce),
        });
        let _ = self.send_frame(1, &payload);
        let _ = self.read_frame();
    }
}

impl Drop for DiscordIpc {
    fn drop(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_owned()
    } else {
        s.chars().take(max_chars.saturating_sub(1)).collect::<String>() + "…"
    }
}

fn acquire_single_instance() -> Option<HANDLE> {
    let name: Vec<u16> = "Local\\SandyPascalEdition_DiscordRPC_SingleInstance\0"
        .encode_utf16()
        .collect();
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 1, name.as_ptr());
        if h.is_null() {
            return None;
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return None;
        }
        Some(h)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--once") {
        let cfg = load_config();
        let snap = collect_telemetry(&cfg);
        println!("{}", serde_json::to_string(&snap).unwrap_or_default());
        return;
    }
    if args.iter().any(|a| a == "--probe") {
        let cfg = load_config();
        let out = match DiscordIpc::connect(&cfg.client_id) {
            Ok(ipc) => json!({ "connected": true, "pipe": ipc.pipe_name, "client_id": cfg.client_id }),
            Err(e) => json!({ "connected": false, "error": e, "client_id": cfg.client_id }),
        };
        println!("{out}");
        return;
    }

    let Some(_guard) = acquire_single_instance() else {
        return;
    };

    let launched_at = Instant::now();
    let mut session_start = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut ipc: Option<DiscordIpc> = None;
    let mut active_client_id = String::new();
    let mut last_sent = String::new();
    let mut saw_game = false;

    loop {
        let cfg = load_config();
        if !cfg.enabled {
            if let Some(mut conn) = ipc.take() {
                conn.clear_activity();
            }
            return;
        }

        let snap = collect_telemetry(&cfg);
        if snap.game_running {
            if !saw_game {
                saw_game = true;
                session_start = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
            }
        } else if !cfg.keep_when_idle {
            // Grace period on launch (30s) so launcher can spawn RPC right before vodka.exe starts.
            if saw_game || launched_at.elapsed() > Duration::from_secs(30) {
                if let Some(mut conn) = ipc.take() {
                    conn.clear_activity();
                }
                return;
            }
        }

        if active_client_id != cfg.client_id {
            if let Some(mut conn) = ipc.take() {
                conn.clear_activity();
            }
            active_client_id = cfg.client_id.clone();
            last_sent.clear();
        }

        if ipc.is_none() {
            ipc = DiscordIpc::connect(&cfg.client_id).ok();
            last_sent.clear();
        }

        let signature = format!(
            "{}|{}|{}|{}|{}",
            snap.details, snap.state, cfg.large_image, cfg.small_image, cfg.show_elapsed
        );
        if signature != last_sent
            && let Some(conn) = ipc.as_mut()
        {
            match conn.set_activity(&snap, &cfg, session_start) {
                Ok(()) => last_sent = signature,
                Err(_) => {
                    ipc = None;
                    last_sent.clear();
                }
            }
        }

        thread::sleep(Duration::from_secs(4));
    }
}

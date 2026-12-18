use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
};
pub const EXE: &str = "game_scarlett_master.exe";
const ARCHIVES: &[&str] = &[
    "anim",
    "appdata0",
    "audio",
    "common",
    "data",
    "levels",
    "movies",
    "navmeshes",
    "packs",
    "script",
    "shaders",
    "textures",
];
#[derive(Default)]
struct Search {
    running: bool,
    found: Vec<PathBuf>,
}
static SEARCH: Mutex<Search> = Mutex::new(Search {
    running: false,
    found: Vec::new(),
});
pub fn input(s: &str) -> PathBuf {
    let p = PathBuf::from(s.trim().trim_matches('"'));
    if p.file_name().is_some_and(|f| f.eq_ignore_ascii_case(EXE)) {
        p.parent().unwrap_or(&p).to_owned()
    } else {
        p
    }
}
pub fn validate(dir: &Path) -> Result<(), String> {
    let mut bad = Vec::new();
    for name in std::iter::once(EXE.to_owned()).chain(ARCHIVES.iter().map(|s| format!("{s}.rpf"))) {
        let f = dir.join(&name);
        if !fs::File::open(&f)
            .and_then(|h| h.metadata())
            .is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            bad.push(match fs::read_link(&f) {
                Ok(target) => format!("{name} → {}", target.display()),
                Err(_) => name,
            });
        }
    }
    let pack = dir.join("pack");
    if !fs::read_dir(&pack)
        .is_ok_and(|mut entries| entries.any(|e| e.is_ok_and(|e| e.path().exists())))
    {
        bad.push(match fs::read_link(&pack) {
            Ok(target) => format!("pack → {}", target.display()),
            Err(_) => "pack".into(),
        });
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "В {} отсутствуют, пусты или недоступны файлы игры. Проверьте диски и ссылки.\n{}",
            dir.display(),
            bad.join("\n")
        ))
    }
}
pub fn resolve(root: &Path, manual: &str) -> PathBuf {
    let p = input(manual);
    if p.is_absolute() && p.join(EXE).is_file() {
        return p;
    }
    for parent in root.ancestors().take(3).chain(
        std::env::var_os("SP_BUNDLE_DIR")
            .as_deref()
            .map(Path::new)
            .into_iter()
            .flat_map(|p| p.ancestors().take(3)),
    ) {
        for d in [parent.join("Game"), parent.to_owned()] {
            if d.join(EXE).is_file() {
                return d;
            }
        }
    }
    let search = SEARCH.lock().unwrap();
    if !search.running
        && let [only] = search.found.as_slice()
    {
        return only.clone();
    }
    root.join("Game")
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
}
fn disks() -> Vec<PathBuf> {
    let mask = unsafe { GetLogicalDrives() };
    (0..26)
        .filter_map(|i| {
            if mask & (1 << i) == 0 {
                return None;
            }
            let path = format!("{}:\\", (b'A' + i) as char);
            let w: Vec<u16> = path.encode_utf16().chain([0]).collect();
            (unsafe { GetDriveTypeW(w.as_ptr()) } == 3).then(|| PathBuf::from(path))
        })
        .collect()
}
fn scan(roots: Vec<PathBuf>, mut report: impl FnMut(PathBuf)) {
    let mut queue = std::collections::VecDeque::from(roots);
    let mut count = 0;
    while let Some(dir) = queue.pop_front() {
        count += 1;
        if count % 64 == 0 {
            std::thread::sleep(std::time::Duration::from_millis(8))
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut dirs = Vec::new();
        let mut candidate = false;
        for e in entries.flatten() {
            let name = e.file_name();
            if name.eq_ignore_ascii_case(EXE) {
                candidate = true;
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if !m.is_dir() {
                continue;
            }
            let key = name.to_string_lossy().to_ascii_lowercase();
            if matches!(
                key.as_str(),
                "windows"
                    | "appdata"
                    | "$recycle.bin"
                    | "system volume information"
                    | ".git"
                    | "node_modules"
                    | "winsxs"
                    | "windowsapps"
            ) {
                continue;
            }
            if m.file_attributes() & 0x400 != 0 {
                if key == "game" && e.path().join(EXE).is_file() && validate(&e.path()).is_ok() {
                    report(e.path())
                }
                continue;
            }
            dirs.push(e.path());
        }
        if candidate && validate(&dir).is_ok() {
            report(dir);
            continue;
        }
        queue.extend(dirs);
    }
}
pub fn start() {
    let mut state = SEARCH.lock().unwrap();
    if state.running {
        return;
    }
    state.running = true;
    state.found.clear();
    std::thread::spawn(|| {
        scan(disks(), |dir| SEARCH.lock().unwrap().found.push(dir));
        SEARCH.lock().unwrap().running = false;
    });
}
pub fn status() -> serde_json::Value {
    let state = SEARCH.lock().unwrap();
    serde_json::json!({"running":state.running,"found":state.found})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_installation() {
        if let Some(root) = std::env::var_os("SP_TEST_GAME_ROOT") {
            let root = PathBuf::from(root);
            let dir = resolve(&root, "");
            assert_eq!(dir, root.ancestors().nth(2).unwrap().join("Game"));
            validate(&dir).unwrap();
        }
    }
    #[test]
    fn layouts() {
        let tmp = std::env::temp_dir().join(format!(
            "sp-layout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&tmp).unwrap();
        let d = tmp.join("Игры/Новая папка/Title");
        fs::create_dir_all(d.join("pack")).unwrap();
        fs::write(d.join("pack/test"), [1]).unwrap();
        fs::write(d.join(EXE), [1]).unwrap();
        for name in ARCHIVES {
            fs::write(d.join(format!("{name}.rpf")), [1]).unwrap()
        }
        assert_eq!(input(&format!("\"{}\"", d.join(EXE).display())), d);
        assert_eq!(resolve(&tmp, d.to_str().unwrap()), d);
        fs::write(tmp.join(EXE), [1]).unwrap();
        let mut hits = vec![];
        scan(vec![tmp.clone()], |p| hits.push(p));
        assert_eq!(hits, vec![d.clone()]);
        fs::write(d.join("levels.rpf"), []).unwrap();
        assert!(validate(&d).unwrap_err().contains("levels.rpf"));
        let b = tmp.join("Другая копия");
        fs::create_dir_all(&b).unwrap();
        fs::write(b.join(EXE), [1]).unwrap();
        let mut remaining = vec![];
        scan(vec![tmp.clone()], |p| remaining.push(p));
        assert!(remaining.is_empty());
        fs::remove_dir_all(tmp).unwrap();
    }
}

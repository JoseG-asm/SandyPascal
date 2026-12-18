use serde_json::{json, Value};
use std::{fs, path::Path};

pub fn merge(v: &mut Value, root: &Path) {
    let Some(pid) = v["pid"].as_u64() else { return };
    let Ok(file) = fs::File::open(root.join(format!("scene-{pid}.json"))) else {
        return;
    };
    let Ok(m) = file.metadata() else { return };
    if m.len() > 16384
        || !m
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|d| d.as_secs() < 4)
    {
        return;
    }
    if let Ok(s) = serde_json::from_reader(file) {
        apply(v, &s);
    }
}
fn apply(v: &mut Value, s: &Value) {
    if s["schema"] != 1 || v["pid"] != s["pid"] || v["pid"].as_u64().is_none() {
        return;
    }
    let stage = v["stage"].as_str().unwrap_or_default().to_owned();
    if s["loading"] == true {
        v["stage"] = json!("Загрузка");
        v["on_mission"] = Value::Null;
        return;
    }
    if matches!(stage.as_str(), "Меню" | "Компиляция PSO") {
        v["on_mission"] = Value::Null;
        return;
    }
    if s["switching"] == true {
        v["stage"] = json!("Смена героя");
        return;
    }
    if s["player"] != true {
        return;
    }
    for key in ["character", "location", "mission"] {
        if let Some(text) = s[key].as_str().filter(|t| !t.is_empty() && t.len() < 512) {
            if key != "mission" || v["on_mission"] != false {
                v[key] = json!(text)
            }
        }
    }
    if let (Some(done), Some(total)) = (s["story_done"].as_u64(), s["story_total"].as_u64()) {
        if done <= total && total > 0 {
            v["story_done"] = json!(done);
            v["story_total"] = json!(total);
        }
    }
    if matches!(stage.as_str(), "Пауза" | "Карта" | "Магазин" | "Диалог") {
        return;
    }
    if s["possible_scene"] == true {
        v["stage"] = json!("Катсцена ≈");
    } else if s["cinema"] == true {
        v["stage"] = json!("Кинокамера")
    } else if v["mission"].is_string() || v["on_mission"] == true {
        v["stage"] = json!("Миссия")
    } else if stage == "В игре" && s["gameplay"] == true && v["on_mission"] == false {
        v["stage"] = json!("Свободный мир")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transitions() {
        let s = json!({"schema":1,"pid":23,"player":true,"gameplay":true,"mission":"test","character":"A","location":"B"});
        for (stage, flag, expected) in [
            ("Пауза", true, "Пауза"),
            ("В игре", true, "Миссия"),
            ("В игре", false, "Свободный мир"),
            ("Карта", false, "Карта"),
            ("Меню", true, "Меню"),
        ] {
            let mut v = json!({"pid":23,"stage":stage,"on_mission":flag});
            apply(&mut v, &s);
            assert_eq!(v["stage"], expected);
            assert_eq!(v["mission"].is_string(), flag && stage != "Меню");
        }
        let mut v = json!({"pid":24});
        apply(&mut v, &s);
        assert!(v["character"].is_null());
        for (key, expected) in [
            ("possible_scene", "Катсцена ≈"),
            ("cinema", "Кинокамера"),
            ("loading", "Загрузка"),
            ("switching", "Смена героя"),
        ] {
            let mut v = json!({"pid":23,"stage":"В игре"});
            let mut scene = s.clone();
            scene[key] = json!(true);
            apply(&mut v, &scene);
            assert_eq!(v["stage"], expected);
        }
    }
}

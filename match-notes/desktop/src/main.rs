#![windows_subsystem = "windows"]
mod export;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{
    env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command, thread,
    time::Duration,
};
use tauri::Manager;
type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn build() -> PathBuf {
    env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .into()
}
fn trial() -> bool {
    env::args().nth(1).as_deref() == Some("--verify-capture")
        && env::var_os("NOTES_TRIAL").is_some()
}
fn root() -> PathBuf {
    if trial()
        && let Some(d) = env::var_os("NOTES_TRIAL")
    {
        return d.into();
    }
    PathBuf::from(env::var_os("LOCALAPPDATA").unwrap()).join("SWB-MatchNotes")
}
fn lock() -> R<fs::File> {
    fs::create_dir_all(root()).map_err(err)?;
    let f = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root().join("capture.lock"))
        .map_err(err)?;
    f.try_lock().map_err(|_| "ログ記録中".to_string())?;
    Ok(f)
}
fn valid(s: &str) -> bool {
    s.len() == 19
        && s.bytes().enumerate().all(|(i, c)| {
            if i == 8 || i == 15 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}
fn load(id: &str) -> R<Value> {
    if !valid(id) {
        return Err("ID不正".into());
    }
    let text = fs::read_to_string(root().join(id).join("notes.json")).map_err(err)?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(err)
}
#[tauri::command]
fn library() -> R<Value> {
    let _guard = lock()?;
    let mut notes = vec![];
    for folder in fs::read_dir(root()).map_err(err)? {
        let f = folder.map_err(err)?;
        let id = f.file_name().to_string_lossy().into_owned();
        if valid(&id) && f.path().join("notes.json").is_file() {
            notes.push(json!({"id":id,"note":load(&id)?}));
        }
    }
    notes.sort_by(|a, b| b["id"].as_str().cmp(&a["id"].as_str()));
    let db = Connection::open_with_flags(
        build().join("notes-index.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    let mut q = db
        .prepare("select id,name from cards order by name")
        .map_err(err)?;
    let cards = q
        .query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(json!({"notes":notes,"cards":cards,"test":trial()}))
}
#[tauri::command]
fn save(id: String, previous: Value, note: Value) -> R<()> {
    let _guard = lock()?;
    if load(&id)? != previous {
        return Err("別の画面で変更されています。再読み込みしてください".into());
    }
    let events = note["events"].as_array().ok_or("イベント不正")?;
    let mut db = Connection::open(root().join("history.sqlite3")).map_err(err)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS sessions(session TEXT PRIMARY KEY,mine TEXT NOT NULL,opponent TEXT NOT NULL,first TEXT NOT NULL,result TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS events(session TEXT NOT NULL REFERENCES sessions(session),seq INTEGER NOT NULL,ms INTEGER NOT NULL,turn INTEGER NOT NULL,side TEXT NOT NULL,action TEXT NOT NULL,card INTEGER NOT NULL,name TEXT NOT NULL,origin TEXT NOT NULL,memo TEXT NOT NULL,PRIMARY KEY(session,seq));").map_err(err)?;
    let tx = db.transaction().map_err(err)?;
    tx.execute("delete from events where session=?1", [&id])
        .map_err(err)?;
    tx.execute(
        "insert or replace into sessions values(?1,?2,?3,?4,?5)",
        params![
            id,
            note["mine"].as_str().unwrap_or(""),
            note["opponent"].as_str().unwrap_or(""),
            note["first"].as_str().unwrap_or("不明"),
            note["result"].as_str().unwrap_or("不明")
        ],
    )
    .map_err(err)?;
    for (i, e) in events.iter().enumerate() {
        tx.execute(
            "insert into events values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                id,
                i,
                e["ms"].as_u64(),
                e["turn"].as_u64().unwrap_or(0),
                e["side"].as_str().unwrap_or("不明"),
                e["action"].as_str().unwrap_or("その他"),
                e["card"].as_u64().unwrap_or(0),
                e["name"].as_str().unwrap_or(""),
                e["origin"].as_str().unwrap_or("不明"),
                e["memo"].as_str().unwrap_or("")
            ],
        )
        .map_err(err)?;
    }
    let dir = root().join(id);
    let tmp = dir.join("notes.json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(&note).map_err(err)?).map_err(err)?;
    fs::rename(tmp, dir.join("notes.json")).map_err(err)?;
    tx.commit().map_err(err)
}
#[tauri::command]
fn folder() -> R<()> {
    let path = root();
    if !trial() {
        Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map_err(err)?;
    }
    Ok(())
}
fn preferences() -> Value {
    let config = fs::read(root().join("settings.json"))
        .ok()
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
        .unwrap_or(Value::Null);
    let frame = match config["frame"].as_str() {
        Some("sky") => "sky",
        Some("none") => "none",
        _ => "pearl",
    };
    json!({"background":config["background"].as_bool().unwrap_or(false),"frame":frame,"score":config["score"].as_bool().unwrap_or(true)})
}

static RESUMED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

#[tauri::command]
fn settings() -> Value {
    let mut prefs = preferences();
    prefs["resumed"] = json!(RESUMED.get().copied().unwrap_or(false));
    prefs
}

#[tauri::command]
fn set_settings(background: bool, frame: String, score: bool) -> R<()> {
    if !matches!(frame.as_str(), "pearl" | "sky" | "none") {
        return Err("選択できない色です".into());
    }
    let _guard = lock()?;
    let tmp = root().join("settings.tmp");
    fs::write(
        &tmp,
        json!({"background":background,"frame":frame,"score":score}).to_string(),
    )
    .map_err(err)?;
    fs::rename(tmp, root().join("settings.json")).map_err(err)
}

fn active_id() -> Option<String> {
    if lock().is_ok() {
        return None;
    }
    fs::read_to_string(root().join("active"))
        .ok()
        .filter(|s| valid(s))
}

#[tauri::command]
fn live_status() -> R<Value> {
    let Some(id) = active_id() else {
        return Ok(Value::Null);
    };
    let start = fs::metadata(root().join(&id))
        .map_err(err)?
        .created()
        .map_err(err)?;
    let elapsed = start.elapsed().unwrap_or_default().as_millis() as u64;
    Ok(json!({"id":id,"ms":elapsed,"events":load(&id)?["events"]}))
}

#[tauri::command]
async fn stop_live(id: String) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        if active_id().as_ref() != Some(&id) {
            return Ok(());
        }
        fs::write(root().join("stop"), b"").map_err(err)?;
        for _ in 0..200 {
            if lock().is_ok() {
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        Err("記録を終了しています。数秒後にもう一度お試しください。".to_owned())
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_path_guard() {
        assert!(valid("20260101-123456-789"));
        assert!(!valid("../../20260101-123456-789"));
        assert!(!valid("20260101-123456-78/"));
    }
}

#[tauri::command]
async fn record(app: tauri::AppHandle) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        drop(lock()?);
        let prefs = preferences();
        let mut cmd = Command::new(build().join("notes-rust/release/swb-pixels.exe"));
        if !trial() {
            cmd.env_remove("NOTES_TRIAL");
        }
        let mut child = cmd
            .arg("--desktop")
            .env("NOTES_FRAME", prefs["frame"].as_str().unwrap_or("pearl"))
            // DETACHED_PROCESS avoids creating a console host during capture.
            .creation_flags(0x00000008)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .map_err(err)?;
        for _ in 0..300 {
            if child.try_wait().map_err(err)?.is_some() {
                let out = child.wait_with_output().map_err(err)?;
                return Err(format!(
                    "記録を開始できません。ゲームを1つだけ開き、最小化を解除してください。{}",
                    if String::from_utf8_lossy(&out.stderr).contains("Ocr") {
                        "Windowsの日本語の文字認識を追加してください。"
                    } else {
                        ""
                    }
                ));
            }
            if fs::read_to_string(root().join("ready")).ok() == Some(child.id().to_string()) {
                if prefs["background"] == true {
                    app.exit(0);
                }
                return Ok(());
            }
            thread::sleep(Duration::from_millis(50));
        }
        fs::write(root().join("stop"), b"").map_err(err)?;
        Err("ゲーム画面を取得できませんでした".into())
    })
    .await
    .map_err(err)?
}
#[tauri::command]
fn test_mode() -> String {
    if trial() {
        env::var("NOTES_TEST_VIEW").unwrap_or_default()
    } else {
        String::new()
    }
}
fn stop_prompt() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(h: usize, text: *const u16, title: *const u16, style: u32) -> i32;
    }
    let text: Vec<_> = "記録を停止して対戦履歴を開きますか？\0"
        .encode_utf16()
        .collect();
    let title: Vec<_> = "ShadowverseWB対戦ノート　記録中\0".encode_utf16().collect();
    // Both buffers remain valid until the modal dialog returns.
    unsafe { MessageBoxW(0, text.as_ptr(), title.as_ptr(), 0x124) == 6 }
}
fn main() {
    if env::args().nth(1).as_deref() == Some("--export-reports") {
        if lock().and_then(|_guard| export::export(&root())).is_err() {
            std::process::exit(1)
        }
        return;
    }
    let _ = RESUMED.set(active_id().is_some());
    let attach = preferences()["background"] == false && active_id().is_some();
    if !attach && lock().is_err() {
        if !stop_prompt() {
            return;
        }
        if fs::write(root().join("stop"), b"").is_err() {
            return;
        }
        for _ in 0..200 {
            if lock().is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(50))
        }
    }
    if !attach && lock().is_err() {
        return;
    }
    let Ok(viewer) = fs::File::create(root().join("viewer.lock")) else {
        return;
    };
    if viewer.try_lock().is_err() {
        return;
    }
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            library,
            save,
            folder,
            record,
            settings,
            set_settings,
            live_status,
            stop_live,
            test_mode
        ])
        .setup(|app| {
            if trial() {
                let w = app.get_webview_window("main").unwrap();
                w.set_title("ShadowverseWB対戦ノート 検証")?;
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("WebView2");
}

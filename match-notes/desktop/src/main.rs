#![windows_subsystem = "windows"]
mod export;
use rusqlite::Connection;
#[path = "../../atomic_save.rs"]
mod atomic_save;
use serde_json::{Value, json};
use std::{
    env, fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::Duration,
};
use tauri::Manager;
type R<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn artifact_root(exe: &Path) -> R<&Path> {
    exe.ancestors()
        .nth(3)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| "実行ファイルの配置を確認できません".into())
}
fn build() -> R<PathBuf> {
    artifact_root(&env::current_exe().map_err(err)?).map(Path::to_owned)
}
fn worker() -> R<Command> {
    Ok(Command::new(
        build()?.join("notes-rust/release/swb-pixels.exe"),
    ))
}
fn startup_check(full: bool) -> R<()> {
    if read_cards()?.is_empty() {
        return Err("empty card catalog".into());
    }
    let status = worker()?
        .arg(if full {
            "--check-install"
        } else {
            "--check-layout"
        })
        .status()
        .map_err(err)?;
    if !status.success() {
        return Err(format!("worker failed: {status}"));
    }
    Ok(())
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
fn load_at(base: &Path, id: &str) -> R<Value> {
    if !valid(id) {
        return Err("ID不正".into());
    }
    let text = fs::read_to_string(base.join(id).join("notes.json")).map_err(err)?;
    let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(err)?;
    validate(&value)?;
    Ok(value)
}
fn validate(note: &Value) -> R<()> {
    let rows = note["events"].as_array().ok_or("行動ログが不正です")?;
    if ["first", "mine", "opponent", "result"]
        .iter()
        .any(|k| !note[*k].is_null() && !note[*k].is_string())
    {
        return Err("対戦情報が不正です".into());
    }
    for row in rows {
        if !row["ms"].is_u64()
            || ["card", "turn"]
                .iter()
                .any(|k| !row[*k].is_null() && !row[*k].is_u64())
            || ["side", "action", "name", "origin", "memo"]
                .iter()
                .any(|k| !row[*k].is_null() && !row[*k].is_string())
        {
            return Err("行動ログの形式が不正です".into());
        }
    }
    Ok(())
}
fn scan(base: &Path) -> R<(Vec<Value>, Vec<String>)> {
    let mut notes = vec![];
    let mut warnings = vec![];
    for entry in fs::read_dir(base).map_err(err)? {
        let f = match entry {
            Ok(f) => f,
            Err(e) => {
                warnings.push(format!("履歴フォルダーの読み取りに失敗しました。{e}"));
                continue;
            }
        };
        let id = f.file_name().to_string_lossy().into_owned();
        if !valid(&id) {
            continue;
        }
        if f.path().join("notes.capture.tmp").is_file() {
            warnings.push(format!(
                "{id} に未反映の記録があります。保存先の notes.capture.tmp をご確認ください。"
            ));
        }
        match load_at(base, &id) {
            Ok(note) => notes.push(json!({"id":id,"note":note})),
            Err(reason) => warnings.push(format!("{id}/notes.json を開けませんでした。{reason}")),
        }
    }
    if let Ok(message) = fs::read_to_string(base.join("record-error.txt"))
        && !message.trim().is_empty()
    {
        warnings.insert(0, format!("前回の記録が中断されました。{}", message.trim()));
    }
    notes.sort_by(|a, b| b["id"].as_str().cmp(&a["id"].as_str()));
    Ok((notes, warnings))
}
#[tauri::command]
fn library() -> R<Value> {
    let _guard = lock()?;
    let (notes, warnings) = scan(&root())?;
    let cards = read_cards()?;
    Ok(json!({"notes":notes,"cards":cards,"warnings":warnings,"test":trial()}))
}
fn read_cards() -> R<Vec<(u32, String)>> {
    let db = Connection::open_with_flags(
        build()?.join("notes-index.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(err)?;
    let mut q = db
        .prepare("select id,name from cards order by name,id")
        .map_err(err)?;
    let cards = q
        .query_map([], |r| Ok((r.get::<_, u32>(0)?, r.get::<_, String>(1)?)))
        .map_err(err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(err)?;
    Ok(cards)
}
#[tauri::command]
fn save(id: String, previous: Value, note: Value) -> R<()> {
    let _guard = lock()?;
    save_at(&root(), id, previous, note)
}
fn save_at(base: &Path, id: String, previous: Value, note: Value) -> R<()> {
    if load_at(base, &id)? != previous {
        return Err("別の画面で変更されています。再読み込みしてください".into());
    }
    validate(&note)?;
    let data = serde_json::to_vec_pretty(&note).map_err(err)?;
    atomic_save::save(&base.join(id), &data, false).map_err(err)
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
    Ok(json!({"id":id,"ms":elapsed,"events":load_at(&root(),&id)?["events"]}))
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
    fn layout_from_executable() {
        for root in [
            r"C:\src\build",
            r"D:\任意の 場所\対戦ノート",
            r"\\server\share\notes",
        ] {
            let dir = Path::new(root);
            let exe = dir.join("notes-desktop/release/match-notes.exe");
            assert_eq!(artifact_root(&exe).unwrap(), dir);
        }
        assert!(artifact_root(Path::new("match-notes.exe")).is_err());
    }
    fn sandbox(label: &str) -> PathBuf {
        let serial = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = env::temp_dir().join(format!("notes-test-{label}-{serial}"));
        fs::create_dir(&base).unwrap();
        base
    }
    const GOOD: &str = "20260101-123456-789";
    const BAD: &str = "20260101-123456-790";
    #[test]
    fn invalid_session_does_not_hide_rest() {
        let dir = sandbox("read");
        for (id, data) in [
            (GOOD, r#"{"events":[]}"#),
            (BAD, "{"),
            ("20260101-123456-791", r#"{"events":[null]}"#),
        ] {
            fs::create_dir(dir.join(id)).unwrap();
            fs::write(dir.join(id).join("notes.json"), data).unwrap();
        }
        let (notes, warnings) = scan(&dir).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0]["id"], GOOD);
        assert_eq!(warnings.len(), 2);
        assert!(warnings.iter().any(|line| line.contains(BAD)));
        assert_eq!(
            fs::read_to_string(dir.join(BAD).join("notes.json")).unwrap(),
            "{"
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn broken_legacy_db_does_not_block_edit() {
        let dir = sandbox("save");
        let prev = json!({"events":[]});
        let edited = json!({"events":[],"result":"勝利"});
        fs::create_dir(dir.join(GOOD)).unwrap();
        fs::write(dir.join(GOOD).join("notes.json"), prev.to_string()).unwrap();
        fs::write(dir.join("history.sqlite3"), b"corrupt").unwrap();
        save_at(&dir, GOOD.into(), prev.clone(), edited.clone()).unwrap();
        assert!(save_at(&dir, GOOD.into(), prev.clone(), prev).is_err());
        assert_eq!(load_at(&dir, GOOD).unwrap(), edited);
        assert_eq!(fs::read(dir.join("history.sqlite3")).unwrap(), b"corrupt");
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn error_marker_survives_reload() {
        let dir = sandbox("error");
        fs::write(dir.join("record-error.txt"), "保存失敗").unwrap();
        assert!(startup_error(Some(42), &dir).contains("日本語"));
        assert!(startup_error(Some(1), &dir).contains("保存失敗"));
        for _ in 0..2 {
            assert!(scan(&dir).unwrap().1[0].contains("保存失敗"));
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn session_path_guard() {
        assert!(valid("20260101-123456-789"));
        assert!(!valid("../../20260101-123456-789"));
        assert!(!valid("20260101-123456-78/"));
    }
}

fn startup_error(code: Option<i32>, base: &Path) -> String {
    if code == Some(42) {
        return "日本語の文字認識を初期化できません。Windows の言語設定で日本語の OCR を追加してください。".into();
    }
    if let Ok(msg) = fs::read_to_string(base.join("record-error.txt"))
        && !msg.trim().is_empty()
    {
        return format!("記録を開始できません。{}", msg.trim());
    }
    "記録を開始できません。ゲームを1つだけ開き、最小化を解除してください。".into()
}
#[tauri::command]
async fn record(app: tauri::AppHandle) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let guard = lock()?;
        let marker = root().join("record-error.txt");
        if marker.exists() {
            fs::write(marker, b"").map_err(err)?;
        }
        drop(guard);
        let prefs = preferences();
        let mut cmd = worker()?;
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
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(err)?;
        for _ in 0..300 {
            if let Some(status) = child.try_wait().map_err(err)? {
                return Err(startup_error(status.code(), &root()));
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
    if let Some(mode @ ("--check-layout" | "--check-install")) = env::args().nth(1).as_deref() {
        if let Err(reason) = startup_check(mode == "--check-install") {
            eprintln!("{reason}");
            std::process::exit(1);
        }
        return;
    }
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

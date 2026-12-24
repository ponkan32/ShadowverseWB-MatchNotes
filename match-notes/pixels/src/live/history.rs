use super::*;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
#[path = "../../../atomic_save.rs"]
mod atomic_save;

pub struct History {
    dir: PathBuf,
    events: Vec<Value>,
    first: &'static str,
    decks: [&'static str; 2],
    result: String,
}

impl History {
    pub fn open(root: PathBuf) -> Res<Self> {
        fs::create_dir_all(&root)?;
        // Use the same local clock format as legacy IDs without opening the old history DB.
        let clock = rusqlite::Connection::open_in_memory()?;
        let id: String = clock.query_row(
            "SELECT strftime('%Y%m%d-%H%M%S-', 'now','localtime')||substr(strftime('%f','now'),4)",
            [],
            |r| r.get(0),
        )?;
        let dir = root.join(&id);
        fs::create_dir(&dir)?;
        let mut h = Self {
            dir,
            events: vec![],
            decks: ["", ""],
            first: "不明",
            result: "不明".into(),
        };
        h.append(&[event(0, "不明", "ログ", 0, "", "解析開始")])?;
        if desktop() {
            fs::write(root.join("active"), id)?;
        }
        Ok(h)
    }
    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn confirm(&mut self, index: usize, action: &str) -> Res<()> {
        if self.events[index]["action"] != action {
            let old = self.events[index]["action"].take();
            self.events[index]["action"] = json!(action);
            if let Err(e) = self.persist() {
                self.events[index]["action"] = old;
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn verified_order(&mut self, first: &'static str) -> Res<()> {
        if self.first != first {
            let old = self.first;
            self.first = first;
            if let Err(e) = self.persist() {
                self.first = old;
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn set_order(&mut self, first: &'static str) -> Res<()> {
        if self.first == "不明" {
            self.verified_order(first)?;
        }
        Ok(())
    }
    pub fn set_classes(&mut self, classes: [&'static str; 2]) -> Res<()> {
        if self.decks == ["", ""] && !classes.contains(&"") {
            self.decks = classes;
            if let Err(e) = self.persist() {
                self.decks = ["", ""];
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn set_result(&mut self, result: &str) -> Res<()> {
        if self.result == "不明" && matches!(result, "勝利" | "敗北" | "引分") {
            self.result = result.to_owned();
            if let Err(e) = self.persist() {
                self.result = "不明".into();
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn append(&mut self, events: &[Value]) -> Res<()> {
        let len = self.events.len();
        self.events.extend_from_slice(events);
        if let Err(e) = self.persist() {
            self.events.truncate(len);
            return Err(e);
        }
        Ok(())
    }
    fn persist(&self) -> Res<()> {
        let bytes = serde_json::to_vec_pretty(
            &json!({"mine":self.decks[0],"opponent":self.decks[1],"first":self.first,"result":self.result,"events":self.events}),
        )?;
        atomic_save::save(&self.dir, &bytes, true)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn append_recovers_without_replaying_a_batch() {
        let serial = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("notes-append-{serial}"));
        fs::create_dir(&base).unwrap();
        fs::write(base.join("history.sqlite3"), b"broken").unwrap();
        let mut h = History::open(base.clone()).unwrap();
        let tmp = h.dir.join("notes.capture.tmp");
        fs::create_dir(&tmp).unwrap();
        let play = [event(2, "相手", "プレイ", 1, "test", "")];
        assert!(h.append(&play).is_err());
        assert_eq!(h.len(), 1);
        fs::remove_dir(tmp).unwrap();
        h.append(&play).unwrap();
        h.set_result("勝利").unwrap();
        h.set_result("敗北").unwrap();
        let saved: Value =
            serde_json::from_slice(&fs::read(h.dir.join("notes.json")).unwrap()).unwrap();
        assert_eq!(saved["result"], "勝利");
        assert_eq!(saved["events"].as_array().unwrap().len(), 2);
        assert_eq!(fs::read(base.join("history.sqlite3")).unwrap(), b"broken");
        fs::remove_dir_all(base).unwrap();
    }
}

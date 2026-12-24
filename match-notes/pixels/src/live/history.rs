use super::*;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
pub struct History {
    db: Connection,
    id: String,
    dir: PathBuf,
    events: Vec<Value>,
    first: &'static str,
    decks: [&'static str; 2],
}
impl History {
    pub fn open(root: PathBuf) -> Res<Self> {
        fs::create_dir_all(&root)?;
        let db = Connection::open(root.join("history.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS sessions(session TEXT PRIMARY KEY NOT NULL,mine TEXT NOT NULL,opponent TEXT NOT NULL,first TEXT NOT NULL,result TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS events(session TEXT NOT NULL REFERENCES sessions(session) ON DELETE CASCADE,seq INTEGER NOT NULL,ms INTEGER NOT NULL,turn INTEGER NOT NULL,side TEXT NOT NULL,action TEXT NOT NULL,card INTEGER NOT NULL,name TEXT NOT NULL,origin TEXT NOT NULL,memo TEXT NOT NULL,PRIMARY KEY(session,seq));
 CREATE INDEX IF NOT EXISTS events_card ON events(card,side,session);")?;
        let id: String = db.query_row(
            "SELECT strftime('%Y%m%d-%H%M%S-', 'now','localtime')||substr(strftime('%f','now'),4)",
            [],
            |r| r.get(0),
        )?;
        let dir = root.join(&id);
        fs::create_dir(&dir)?;
        db.execute("insert into sessions values(?1,'','','不明','不明')", [&id])?;
        eprintln!("履歴 {}", dir.display());
        let mut h = Self {
            db,
            id,
            dir,
            events: vec![],
            decks: ["", ""],
            first: "不明",
        };
        h.append(&[event(0, "不明", "ログ", 0, "", "解析開始")])?;
        if desktop() {
            fs::write(root.join("active"), &h.id)?;
        }
        Ok(h)
    }
    pub fn len(&self) -> usize {
        self.events.len()
    }
    pub fn confirm(&mut self, index: usize, action: &str) -> Res<()> {
        if self.events[index]["action"] != action {
            self.db.execute(
                "UPDATE events SET action=?1 WHERE session=?2 AND seq=?3",
                params![action, self.id, index],
            )?;
            self.events[index]["action"] = json!(action);
            self.append(&[])?;
        }
        Ok(())
    }
    pub fn verified_order(&mut self, first: &'static str) -> Res<()> {
        if self.first == first {
            return Ok(());
        }
        self.first = first;
        self.append(&[])
    }
    pub fn set_order(&mut self, first: &'static str) -> Res<()> {
        if self.first != "不明" {
            return Ok(());
        }
        self.first = first;
        self.append(&[])
    }
    pub fn set_classes(&mut self, classes: [&'static str; 2]) -> Res<()> {
        if self.decks != ["", ""] || classes.contains(&"") {
            return Ok(());
        }
        self.decks = classes;
        self.append(&[])
    }
    pub fn append(&mut self, events: &[Value]) -> Res<()> {
        let tx = self.db.transaction()?;
        for e in events {
            tx.execute("insert into events(session,seq,ms,turn,side,action,card,name,origin,memo) values(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",params![self.id,self.events.len(),e["ms"].as_u64(),e["turn"].as_u64(),e["side"].as_str(),e["action"].as_str(),e["card"].as_u64(),e["name"].as_str(),e["origin"].as_str(),e["memo"].as_str()])?;
            self.events.push(e.clone());
        }
        if events.is_empty() {
            tx.execute(
                "UPDATE sessions SET mine=?1,opponent=?2,first=?3 WHERE session=?4",
                params![self.decks[0], self.decks[1], self.first, self.id],
            )?;
        }
        let tmp = self.dir.join("notes.json.tmp");
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(
                &json!({"mine":self.decks[0],"opponent":self.decks[1],"first":self.first,"result":"不明","events":self.events}),
            )?,
        )?;
        fs::rename(tmp, self.dir.join("notes.json"))?;
        tx.commit()?;
        Ok(())
    }
}

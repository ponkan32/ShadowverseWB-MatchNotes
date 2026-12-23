"""Text-only SQLite index. notes.json remains the source for a full rebuild."""
import argparse
from contextlib import closing, contextmanager
import json
from pathlib import Path
import re
import sqlite3
import sys


SESSION = re.compile(r"[0-9]{8}-[0-9]{6}-[0-9]{3}")
DB_NAME = "history.sqlite3"


@contextmanager
def _transaction(root):
    with closing(sqlite3.connect(root / DB_NAME, timeout=10)) as db, db:
        db.execute("PRAGMA foreign_keys = ON")
        db.execute("BEGIN IMMEDIATE")
        db.execute("""
            CREATE TABLE IF NOT EXISTS sessions (
                session TEXT PRIMARY KEY NOT NULL,
                mine TEXT NOT NULL, opponent TEXT NOT NULL,
                first TEXT NOT NULL, result TEXT NOT NULL
            )
        """)
        db.execute("""
            CREATE TABLE IF NOT EXISTS events (
                session TEXT NOT NULL REFERENCES sessions(session) ON DELETE CASCADE,
                seq INTEGER NOT NULL, ms INTEGER NOT NULL, turn INTEGER NOT NULL,
                side TEXT NOT NULL, action TEXT NOT NULL, card INTEGER NOT NULL,
                name TEXT NOT NULL, origin TEXT NOT NULL, memo TEXT NOT NULL,
                PRIMARY KEY (session, seq)
            )
        """)
        db.execute("CREATE INDEX IF NOT EXISTS events_card ON events(card, side, session)")
        yield db


def _text(row, key, default=""):
    value = row.get(key, default)
    if not isinstance(value, str):
        raise ValueError(f"{key} は文字列で指定してください")
    return value


def _rows(session, events):
    for seq, event in enumerate(events):
        if not isinstance(event, dict):
            raise ValueError(f"events[{seq}] の形式が不正です")
        ms, turn, card = event.get("ms"), event.get("turn", 0), event.get("card", 0)
        if any(type(v) is not int or not 0 <= v < 2**63 for v in (ms, turn, card)):
            raise ValueError(f"events[{seq}] の時刻・ターン・カードIDには非負整数が必要です")
        yield (session, seq, ms, turn, _text(event, "side"), _text(event, "action"),
               card, _text(event, "name"), _text(event, "origin", "不明"), _text(event, "memo"))


def _replace(db, session, note):
    if not isinstance(session, str) or not SESSION.fullmatch(session):
        raise ValueError("対戦IDは yyyyMMdd-HHmmss-fff 形式で指定してください")
    if not isinstance(note, dict) or not isinstance(note.get("events"), list):
        raise ValueError("対戦メモには events 配列が必要です")
    db.execute("""
        INSERT INTO sessions(session, mine, opponent, first, result)
        VALUES (?, ?, ?, ?, ?)
        ON CONFLICT(session) DO UPDATE SET
            mine=excluded.mine, opponent=excluded.opponent,
            first=excluded.first, result=excluded.result
    """, (session, _text(note, "mine"), _text(note, "opponent"),
          _text(note, "first", "不明"), _text(note, "result", "不明")))
    db.execute("DELETE FROM events WHERE session=?", (session,))
    db.executemany("""
        INSERT INTO events(session, seq, ms, turn, side, action, card, name, origin, memo)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    """, _rows(session, note["events"]))


def store(root: Path, session: str, note: dict) -> None:
    """Atomically replace one match, preserving order even for equal timestamps."""
    root.mkdir(parents=True, exist_ok=True)
    with _transaction(root) as db:
        _replace(db, session, note)


def rebuild(root: Path) -> tuple[int, int]:
    """Replace the index only when every session file can be read and imported."""
    if not root.is_dir():
        raise ValueError("記録フォルダーがありません")
    sessions = events = 0
    with _transaction(root) as db:
        db.execute("DELETE FROM sessions")
        for folder in sorted(root.iterdir()):
            if not SESSION.fullmatch(folder.name) or not folder.is_dir():
                continue
            path = folder / "notes.json"
            if not path.is_file():
                continue
            try:
                note = json.loads(path.read_text(encoding="utf-8-sig"))
                _replace(db, folder.name, note)
            except (OSError, ValueError) as error:
                raise ValueError(f"{folder.name}/notes.json: {error}") from error
            sessions += 1
            events += len(note["events"])
    return sessions, events


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("session", nargs="?")
    args = parser.parse_args()
    root = args.root
    if args.session:
        if not SESSION.fullmatch(args.session):
            parser.error("invalid session")
        store(root,args.session,json.loads((root/args.session/"notes.json").read_bytes()))
        sys.exit(0)
    try:
        sessions, events = rebuild(root)
    except (ValueError, OSError, sqlite3.Error) as error:
        parser.exit(1, f"対戦履歴を再構築できませんでした。{error}\n")
    print(f"{sessions}戦、イベント{events}件を保存しました。{root / DB_NAME}")

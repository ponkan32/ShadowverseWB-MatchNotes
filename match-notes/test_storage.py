from contextlib import closing
import json
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import unittest

from storage import store


FIRST = "20261223-090000-001"
SECOND = "20261223-090000-002"


def sample():
    event = dict(ms=512, turn=1, side="相手", action="公開", card=11111110,
                 name="カード", origin="不明", memo="字'句\n記録", image="discard.jpg")
    return dict(mine="自分A", opponent="相手B", first="先攻", result="勝利",
                events=[event, dict(event, ms=512, card=0, name="", action="ターン終了")])


class History(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.path = self.root / "history.sqlite3"

    def query(self, sql):
        with closing(sqlite3.connect(self.path)) as db:
            return db.execute(sql).fetchall()

    def test_upsert_order_and_text_only(self):
        store(self.root, FIRST, sample())
        store(self.root, SECOND, sample())
        edited = dict(sample(), result="敗北", events=[])
        store(self.root, FIRST, edited)
        store(self.root, FIRST, edited)
        self.assertEqual(self.query("SELECT session, result FROM sessions ORDER BY session"),
                         [(FIRST, "敗北"), (SECOND, "勝利")])
        self.assertEqual(self.query("SELECT session,seq,ms,card,memo FROM events ORDER BY seq"),
                         [(SECOND, 0, 512, 11111110, "字'句\n記録"), (SECOND, 1, 512, 0, "字'句\n記録")])
        self.assertNotIn(b"discard.jpg", self.path.read_bytes())
        self.assertEqual(self.query("PRAGMA foreign_key_check"), [])

    def test_broken_update_rolls_back_partially_inserted_rows(self):
        store(self.root, FIRST, sample())
        before = self.query("SELECT * FROM events ORDER BY seq")
        broken = dict(sample(), mine="変更後")
        broken["events"][0]["memo"] = "変更後"
        broken["events"][1]["ms"] = -1
        with self.assertRaises(ValueError):
            store(self.root, FIRST, broken)
        self.assertEqual(self.query("SELECT mine FROM sessions"), [("自分A",)])
        self.assertEqual(self.query("SELECT * FROM events ORDER BY seq"), before)

    def test_cli_rebuild_and_bad_json(self):
        def run():
            return subprocess.run([sys.executable, str(Path(__file__).with_name("storage.py")),
                                   str(self.root)], capture_output=True, encoding="utf-8")

        store(self.root, FIRST, sample())
        folder = self.root / SECOND
        folder.mkdir()
        note = folder / "notes.json"
        note.write_text(json.dumps(sample(), ensure_ascii=False), encoding="utf-8-sig")
        original = note.read_bytes()
        for _ in range(2):
            result = run()
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("1戦、イベント2件", result.stdout)
        self.assertEqual(note.read_bytes(), original)
        self.assertEqual(self.query("SELECT session FROM sessions"), [(SECOND,)])
        self.assertEqual(self.query("SELECT COUNT(*) FROM events"), [(2,)])
        note.write_text("{", encoding="utf-8")
        result = run()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(SECOND, result.stderr)
        self.assertEqual(self.query("SELECT session FROM sessions"), [(SECOND,)])
        self.assertEqual(self.query("SELECT COUNT(*) FROM events"), [(2,)])


if __name__ == "__main__":
    unittest.main()

import csv
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class Reports(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "reports"

    def match(self, n, first, result, events):
        folder = self.root / f"20261223-080000-{n:03d}"
        folder.mkdir()
        note = dict(mine="自分A", opponent="相手B", first=first, result=result, events=events)
        (folder / "notes.json").write_text(json.dumps(note, ensure_ascii=False), encoding="utf-8-sig")
        return folder

    def run_cli(self, status=0):
        result = subprocess.run([sys.executable, str(Path(__file__).with_name("analysis.py")),
                                 str(self.root)], capture_output=True, encoding="utf-8")
        self.assertEqual(result.returncode, status, result.stderr)
        return result

    def rows(self, file):
        with (self.out / file).open(encoding="utf-8-sig", newline="") as stream:
            return list(csv.DictReader(stream))

    def test_frequency_origin_timing_and_images(self):
        card = dict(card=11111110, name="カード", side="相手", origin="不明", turn=2)
        folder = self.match(1, "先攻", "勝利", [
            dict(card, ms=4500, action="攻撃", turn=4),
            dict(card, ms=200, action="公開", memo="=SUM(1,2)"),
            dict(card, ms=4000, action="プレイ", origin="デッキ", turn=3),
            dict(card, ms=100, action="プレイ", origin="生成"),
            dict(card, ms=500, card=12, action="プレイ", origin="生成"),
            dict(card, ms=600, card=15, side="自分", action="進化"),
            dict(card, ms=900, card=0, name="", action="ターン終了")])
        (folder / "frames").mkdir()
        (folder / "frames/0000000200.jpg").touch()
        self.match(2, "後攻", "敗北", [dict(card, ms=500, action="公開")])
        self.match(3, "先攻", "引分", [])
        self.match(4, "不明", "不明", [])
        self.assertIn("4戦", self.run_cli().stdout)
        events = [json.loads(line) for line in (self.out / "events.jsonl").read_text(
            encoding="utf-8").splitlines()]
        self.assertEqual(len(events), 8)
        self.assertEqual(events[1]["image"], f"{folder.name}/frames/0000000200.jpg")
        self.assertEqual(events[1]["memo"], "=SUM(1,2)")
        self.assertEqual(self.rows("events.csv")[1]["memo"], "'=SUM(1,2)")
        self.assertEqual(events[0]["image"], "")
        card_row, = self.rows("opponent_cards.csv")
        self.assertEqual((card_row["games"], card_row["seen_games"], card_row["seen_rate"],
                          card_row["confirmed_deck_games"], card_row["used_games"]),
                         ("4", "2", "0.5", "1", "1"))
        one, two = self.rows("opponent_first_use.csv")
        self.assertEqual((one["first_seen_ms"], one["first_use_ms"], one["first_use_turn"]),
                         ("200", "4000", "3"))
        self.assertEqual(two["first_use_ms"], "")
        matchups = {r["first"]: r for r in self.rows("matchups.csv")}
        self.assertEqual(matchups["先攻"]["wins"], "1")
        self.assertEqual(matchups["先攻"]["draws"], "1")
        self.assertEqual(matchups["先攻"]["win_rate_decisive"], "1.0")
        self.assertEqual(matchups["後攻"]["losses"], "1")
        self.assertEqual(matchups["不明"]["win_rate_decisive"], "")

    def test_unknown_origins_and_unresolved_cards_stay_in_history_only(self):
        play = dict(ms=10, action="プレイ", side="相手", origin="不明")
        folder = self.match(1, "後攻", "不明", [
            dict(play, card=90001110, name="ゴブリン"),
            dict(play, card=90064220, name="エイラの祈祷", origin="デッキ"),
            dict(play, card=0, name="不明なカード"),
            dict(play, card=10131320, name="ストームブラスト"),
            dict(play, card=10831310, name="ストームブラスト"),
            dict(play, card=10021310, name="メイドの作法", origin="生成"),
        ])
        original = (folder / "notes.json").read_bytes()
        self.run_cli()
        self.assertEqual((folder / "notes.json").read_bytes(), original)
        self.assertEqual(len(self.rows("events.csv")), 6)
        for report in ("opponent_cards.csv", "opponent_first_use.csv"):
            self.assertEqual([row["card"] for row in self.rows(report)], ["10131320", "10831310"])
        self.assertTrue(all(row["confirmed_deck_games"] == "0"
                            for row in self.rows("opponent_cards.csv")))

    def test_missing_id_and_invalid_session(self):
        self.run_cli()
        self.assertEqual(self.rows("events.csv"), [])
        self.match(1, "先攻", "不明", [dict(ms=0, side="相手", card=0, action="公開", name="名前のみ")])
        self.run_cli()
        self.assertEqual(self.rows("opponent_cards.csv")[0]["name"], "名前のみ")
        original = (self.out / "events.jsonl").read_bytes()
        self.match(2, "先攻", "勝利", [dict(ms=-1)])
        self.assertIn("002/notes.json", self.run_cli(1).stderr)
        self.assertEqual((self.out / "events.jsonl").read_bytes(), original)


if __name__ == "__main__":
    unittest.main()

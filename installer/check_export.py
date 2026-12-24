"""Compare installed CSV/JSONL exports with the reference using temporary data."""
import csv
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

base = Path(__file__).resolve().parents[1]
exe = Path(sys.argv[1]).resolve()
sys.path.insert(0,str(base / 'match-notes'))
from analysis import export


def reports(root):
    data = {}
    for path in (root/'reports').iterdir():
        with path.open(encoding='utf-8-sig', newline='') as stream:
            data[path.name] = ([json.loads(s) for s in stream] if path.suffix=='.jsonl'
                               else list(csv.reader(stream)))
    return data


with tempfile.TemporaryDirectory(prefix="対戦ノート ") as tmp:
    root = Path(tmp) / "SWB-MatchNotes"
    root.mkdir()
    for i,result in enumerate(["敗北","勝利","勝利","引分","不明"]):
        folder = root / f'20000101-123456-{i:03}'
        folder.mkdir()
        events = []
        if i!=3:
            for j,side in enumerate(["相手","相手","自分","相手"]):
                events.append(dict(ms=(5-j)*2100,side=side,action="公開" if j==3 else "プレイ",
                                   turn=j+1,origin=["生成","デッキ","不明","不明"][j],
                                   card=10021310,name="メイドの作法",memo="=A1,改行\n日本語"))
            for card, name in [(90001110, "ゴブリン"), (0, "不明なカード"),
                               (10131320, "ストームブラスト"), (10831310, "ストームブラスト")]:
                events.append(dict(ms=800, side="相手", action="プレイ", turn=1,
                                   origin="不明", card=card, name=name, memo=""))
        note = dict(mine="検証",opponent="ロイヤル",first="先攻",result=result,events=events)
        (folder/'notes.json').write_text(json.dumps(note,ensure_ascii=False),encoding="utf-8-sig")
    export(root)
    expected=reports(root)
    assert len(expected)==5
    assert len(expected["events.jsonl"]) == 32
    cards = expected["opponent_cards.csv"][1:]
    assert [row[1] for row in cards] == ["10021310", "10131320", "10831310"]
    assert [row[5] for row in cards] == ["4", "0", "0"]
    (root/'reports').rename(root/'expected')
    cmd = [exe, "--export-reports"]
    env = {**os.environ, "LOCALAPPDATA": tmp}
    if os.name == "nt":
        import msvcrt
        with (root / "capture.lock").open("wb") as handle:
            msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            assert subprocess.run(cmd, env=env, timeout=15).returncode == 1
            assert not (root / "reports").exists()
    subprocess.run(cmd, env=env, check=True, timeout=15)
    got=reports(root)
    assert got.keys()==expected.keys()
    for key in expected:
        assert got[key]==expected[key], (key,got[key][:3],expected[key][:3])
    print("All 5 installed reports match")

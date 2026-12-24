"""Export manually annotated matches. No screen, input, or network access."""
import argparse
import csv
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

SESSION = re.compile(r"[0-9]{8}-[0-9]{6}-[0-9]{3}")
USES = {"プレイ", "結晶", "進化", "超進化", "攻撃"}
EVENT_FIELDS = (
    "session", "mine", "opponent", "first", "result", "ms", "turn", "side",
    "action", "card", "name", "origin", "memo", "image",
)


def write_csv(path, fields, rows):
    # CSV is for spreadsheets. Keep the unescaped source text in JSONL.
    def cell(value):
        if isinstance(value, str) and value.lstrip().startswith(("=", "+", "-", "@")):
            return "'" + value
        return value

    with path.open("w", encoding="utf-8-sig", newline="") as stream:
        writer = csv.writer(stream)
        writer.writerow(fields)
        for row in rows:
            writer.writerow(map(cell, row))


def read_match(folder):
    note = json.loads((folder / "notes.json").read_text(encoding="utf-8-sig"))
    if not isinstance(note, dict) or not isinstance(note.get("events", []), list):
        raise ValueError("対戦メモの形式が不正です")
    meta = {"session": folder.name}
    for key in ("mine", "opponent", "first", "result"):
        meta[key] = (note.get(key) or "").strip() or "不明"
    if meta["first"] not in {"先攻", "後攻", "不明"} or meta["result"] not in {
        "勝利", "敗北", "引分", "不明"
    }:
        raise ValueError("先後または勝敗の値が不正です")
    events = []
    for item in note.get("events", []):
        if not isinstance(item, dict):
            raise ValueError("イベントの形式が不正です")
        ms, turn, card = (item.get(k, 0) for k in ("ms", "turn", "card"))
        if "ms" not in item or any(type(v) is not int or v < 0 for v in (ms, turn, card)):
            raise ValueError("時刻・ターン・カードIDには非負整数が必要です")
        image = folder / "frames" / f"{ms:010d}.jpg"
        event = dict(meta, ms=ms, turn=turn, card=card,
                     image=image.relative_to(folder.parent).as_posix() if image.is_file() else "")
        for key in ("side", "action", "name", "origin", "memo"):
            event[key] = item.get(key) or ""
            if not isinstance(event[key], str):
                raise ValueError(f"{key} には文字列が必要です")
        event["origin"] = event["origin"].strip() or "不明"
        events.append(event)
    return meta, sorted(events, key=lambda e: e["ms"])


def export(root):
    if not root.is_dir():
        raise ValueError("記録フォルダーがありません")
    games = Counter()
    matchups = defaultdict(Counter)
    seen = defaultdict(list)
    events = []
    missing = 0
    for folder in sorted(root.iterdir()):
        if not SESSION.fullmatch(folder.name) or not (folder / "notes.json").is_file():
            continue
        try:
            meta, rows = read_match(folder)
        except (ValueError, AttributeError, OSError) as exc:
            raise ValueError(f"{folder.name}/notes.json: {exc}") from exc
        opponent = meta["opponent"]
        games[opponent] += 1
        matchups[meta["mine"], opponent, meta["first"]][meta["result"]] += 1
        events.extend(rows)
        for event in rows:
            if not event["image"]:
                missing += 1
            # Automatic notes from earlier versions often omit token provenance.
            if (event["side"] != "相手" or event["origin"] == "生成"
                    or 90_000_000 <= event["card"] < 100_000_000):
                continue
            name = event["name"].strip()
            if event["card"] or name not in ("", "不明なカード"):
                # Different IDs can have the same name. Never guess a missing ID.
                key = (opponent, event["card"], "" if event["card"] else name)
                seen[key, folder.name].append(event)

    out = root / "reports"
    out.mkdir(exist_ok=True)
    with (out / "events.jsonl").open("w", encoding="utf-8", newline="\n") as stream:
        for event in events:
            stream.write(json.dumps(event, ensure_ascii=False) + "\n")
    write_csv(out / "events.csv", EVENT_FIELDS,
              ([e[key] for key in EVENT_FIELDS] for e in events))
    results = []
    for key, counts in sorted(matchups.items()):
        wins, losses = counts["勝利"], counts["敗北"]
        rate = round(wins / (wins + losses), 6) if wins + losses else ""
        results.append((*key, sum(counts.values()), wins, losses, counts["引分"], counts["不明"], rate))
    write_csv(out / "matchups.csv",
              ("mine", "opponent", "first", "games", "wins", "losses", "draws",
               "unknown", "win_rate_decisive"), results)

    per_match = []
    totals = defaultdict(Counter)
    names = {}
    for (key, session), rows in sorted(seen.items()):
        opponent, card, label = key
        name = next((e["name"].strip() for e in rows if e["name"].strip()), label)
        if name:
            names[key] = name
        first = rows[0]
        use = next((e for e in rows if e["action"] in USES), {})
        confirmed = any(e["origin"] == "デッキ" for e in rows)
        per_match.append((session, opponent, card, name, int(confirmed),
                          first["ms"], first["turn"], first["image"],
                          use.get("ms"), use.get("turn"), use.get("action"), use.get("image")))
        totals[key].update(seen=1, confirmed=int(confirmed), used=int(bool(use)))
    write_csv(out / "opponent_first_use.csv",
              ("session", "opponent", "card", "name", "deck_confirmed",
               "first_seen_ms", "first_seen_turn", "first_seen_image",
               "first_use_ms", "first_use_turn", "first_action", "first_use_image"), per_match)
    frequency = []
    for key, counts in sorted(totals.items()):
        opponent, card, _ = key
        frequency.append((opponent, card, names.get(key, ""), games[opponent], counts["seen"],
                          counts["confirmed"], counts["used"], round(counts["seen"] / games[opponent], 6)))
    write_csv(out / "opponent_cards.csv",
              ("opponent", "card", "name", "games", "seen_games", "confirmed_deck_games",
               "used_games", "seen_rate"), frequency)
    print(f"{sum(games.values())}戦、イベント{len(events)}件、画像なし{missing}件。出力先 {out}")
    print("相手カードはトークンと未特定カードを除いた観測試合数です。デッキの採用枚数は推定していません。")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    sys.stderr.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    try:
        export(parser.parse_args().root)
    except (OSError, ValueError) as error:
        parser.exit(1, f"集計できませんでした。{error}\n")

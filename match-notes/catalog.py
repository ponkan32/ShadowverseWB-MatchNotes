"""Build card references locally; --add-set opts in to new official card IDs."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import json
from pathlib import Path
import re
import sqlite3
import tempfile
import time
import urllib.request as web

import cv2
import numpy as np

ROOT = Path(__file__).resolve().parents[1]
DB = ROOT / "build/notes-cards.sqlite3"
IDS = Path(__file__).with_name("card_ids.txt")
BASE = "https://shadowverse-wb.com"


def fetch(path):
    for n in range(3):
        try:
            with web.urlopen(web.Request(BASE + path, headers={"Lang": "ja"}), timeout=20) as r:
                return r.read()
        except OSError:
            if n == 2:
                raise
            time.sleep(1 + n)


def download(row, request=fetch):
    cid, name, digest = row
    path = "/uploads/card_image/jpn/card/" + digest + ".png"
    try:
        raw = np.frombuffer(request(path), np.uint8)
        image = cv2.imdecode(raw, cv2.IMREAD_COLOR)
        if image is None or min(image.shape[:2]) < 2:
            raise ValueError("invalid image")
        y, x = image.shape[:2]
        half = cv2.resize(image, (x // 2, y // 2), interpolation=cv2.INTER_AREA)
        ok, png = cv2.imencode(".png", half)
        if not ok:
            raise ValueError("image encoding failed")
        return cid, name, digest, BASE + path, x // 2, y // 2, png.tobytes()
    except (OSError, ValueError, cv2.error) as exc:
        raise ValueError(f"Card image {cid}: {exc}") from exc


def set_id(value):
    if not re.fullmatch(r"10[0-9]{3}", value):
        raise argparse.ArgumentTypeError("Use a five-digit card_set_id beginning with 10")
    return int(value)


def list_cards(number, known, add, request):
    data = json.loads(request(f"/web/CardSet/cardList?card_set_id={number}"))["data"]
    cards = {}
    for detail in data["card_details"].values():
        common = detail["common"]
        cid = common["card_id"]
        if type(cid) is not int or not 10_000_000 <= cid < 100_000_000:
            raise ValueError(f"Invalid card ID in set {number}")
        if cid not in known and not add:
            continue
        if add and cid not in known and cid < 90_000_000 and cid // 100_000 + 9900 != number:
            continue  # Some lists include cards referenced from a different set.
        digest = common.get("card_image_hash")
        if not digest:
            continue
        name = re.sub("<[^>]+>", "", common["name"]).strip()
        if not name or not re.fullmatch(r"[A-Za-z0-9_-]{32}", digest):
            raise ValueError(f"Invalid metadata for card {cid}")
        cards[cid] = (cid, name, digest)
    if add and not any(i // 100_000 + 9900 == number for i in cards):
        raise ValueError(f"No cards in set {number}")
    return cards


def save_ids(path, ids):
    # Keep the existing manifest usable even if a write or rename fails.
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as temp:
        pending = Path(temp.name)
    try:
        pending.write_text("".join(f"{i}\n" for i in sorted(ids)), encoding="ascii", newline="\n")
        pending.replace(path)
    finally:
        pending.unlink(missing_ok=True)


def update(db_path, manifest, additions, request=fetch):
    known = {int(line) for line in manifest.read_text(encoding="ascii").splitlines() if line.strip()}
    # Derive previous pack IDs as well, so a clean build can reconstruct the expanded set.
    packs = {i // 100_000 + 9900 for i in known if i < 90_000_000}
    db_path.parent.mkdir(exist_ok=True)
    with closing(sqlite3.connect(db_path)) as db:
        db.execute("create table if not exists cards(id integer primary key,name text,hash text,"
                   "url text,width integer,height integer,png blob)")
        old = dict(db.execute("select id,hash from cards"))
        if additions and known <= old.keys():
            packs = set()  # Incremental update needs only the requested pack(s).
        items = {}
        for number in sorted(packs | additions):
            try:
                items.update(list_cards(number, known, number in additions, request))
            except (OSError, KeyError, ValueError, TypeError, AttributeError) as exc:
                if number in additions:
                    raise ValueError(f"Cannot add set {number}: {exc}") from exc
                print("Card set", number, exc, flush=True)
        wanted = known | items.keys()
        if missing := wanted - old.keys() - items.keys():
            raise ValueError(f"{len(missing)} card records unavailable. Retry setup.ps1 -UpdateCatalog.")
        work = [row for row in items.values() if old.get(row[0]) != row[2]]
        print("images to fetch", len(work), flush=True)
        with db, ThreadPoolExecutor(6) as pool:
            for n, row in enumerate(pool.map(lambda item: download(item, request), work), 1):
                db.execute("insert or replace into cards values(?,?,?,?,?,?,?)", row)
                if n % 100 == 0:
                    print(n, flush=True)
            db.executemany("update cards set name=? where id=? and name<>?",
                           ((name, i, name) for i, name, _ in items.values()))
            if wanted - {row[0] for row in db.execute("select id from cards")}:
                raise ValueError("Missing images. No changes published.")
    if wanted != known:
        save_ids(manifest, wanted)
    print("catalog", len(wanted), "new", len(wanted - known), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--add-set", type=set_id, action="append", default=[],
                        help="Official card_set_id, repeat for multiple packs")
    try:
        update(DB, IDS, set(parser.parse_args().add_set))
    except (OSError, ValueError, sqlite3.Error) as error:
        raise SystemExit(str(error)) from error

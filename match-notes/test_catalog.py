import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
import unittest

import cv2
import numpy as np

import catalog


class CatalogUpdate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.manifest = Path(tmp.name) / "card_ids.txt"
        self.db = Path(tmp.name) / "catalog.sqlite3"
        self.manifest.write_text("10131320\n", encoding="ascii")
        self.requests = []
        self.broken = set()
        self.cards = {
            10001: [10131320, 10133330],
            10012: [11231320, 90001110],
            10013: [11331320, 11331330],
        }
        self.image = cv2.imencode(".png", np.full((12, 8, 3), 56, dtype=np.uint8))[1].tobytes()

    def request(self, path):
        self.requests.append(path)
        if path.startswith("/uploads/card_image/jpn/card/"):
            return b"bad image" if int(Path(path).stem, 16) in self.broken else self.image
        pack = int(path.split("=")[1])
        items = {str(i): {"common": {"card_id": i, "name": f"<b>名前{i}</b>",
                                     "card_image_hash": f"{i:032x}"}}
                 for i in self.cards.get(pack, [])}
        return json.dumps({"data": {"card_details": items}}).encode()

    def records(self):
        with closing(sqlite3.connect(self.db)) as db:
            return db.execute("select id,name,width,height,png from cards order by id").fetchall()

    def test_explicit_pack_preserves_previous_cards_and_rebuilds(self):
        catalog.update(self.db, self.manifest, set(), self.request)
        self.assertEqual([r[0] for r in self.records()], [10131320])
        self.requests.clear()
        catalog.update(self.db, self.manifest, {10012}, self.request)
        self.assertEqual(len(self.requests), 3)
        expected = self.records()
        self.assertEqual(expected[1][:4], (11231320, "名前11231320", 4, 6))
        self.assertEqual(self.manifest.read_bytes(), b"10131320\n11231320\n90001110\n")
        self.requests.clear()
        catalog.update(self.db, self.manifest, {10012}, self.request)
        self.assertEqual(len(self.requests), 1)
        self.db = self.db.with_name("rebuilt.sqlite3")
        catalog.update(self.db, self.manifest, set(), self.request)
        self.assertEqual(self.records(), expected)

    def test_failed_update_does_not_publish_partial_changes(self):
        catalog.update(self.db, self.manifest, set(), self.request)
        previous = self.records()
        self.broken.add(11331330)
        for pack in (10013, 10014):
            with self.assertRaises(ValueError):
                catalog.update(self.db, self.manifest, {pack}, self.request)
            self.assertEqual(self.records(), previous)
            self.assertEqual(self.manifest.read_text(), "10131320\n")

    def test_shrink_preserves_white_art_and_filters_edges_in_premultiplied_alpha(self):
        image = np.full((4, 6, 4), 255, np.uint8)
        image[:, :, 3] = 0  # hidden white outside the frame
        image[0, 0] = (10, 30, 90, 255)
        image[:2, 2:4, 3] = 255  # white artwork inside the frame
        raw = cv2.imencode('.png', image)[1].tobytes()
        row = catalog.download((1, 'card', 'a' * 32), lambda _: raw)
        small = cv2.imdecode(np.frombuffer(row[-1], np.uint8), cv2.IMREAD_UNCHANGED)
        self.assertEqual(small.shape, (2, 3, 4))
        self.assertEqual(small[0].tolist(), [[10, 30, 90, 64], [255] * 4, [0] * 4])

    def test_targeted_rgb_migration_and_idempotence(self):
        self.cards[10011] = [11101110, 10133330, 90001110]
        ids = [10131320, 10133330, 11101110, 90001110]
        self.manifest.write_text(''.join(f'{i}\n' for i in ids), encoding='ascii')
        catalog.update(self.db, self.manifest, set(), self.request)
        rebuilt = self.records()
        with closing(sqlite3.connect(self.db)) as db, db:
            db.execute('update cards set png=?', (self.image,))
        self.requests.clear()
        catalog.update(self.db, self.manifest, {10011}, self.request)
        self.assertEqual(len(self.requests), 4)  # one list plus three images, not the old pack
        self.assertEqual(self.records()[0][-1], self.image)
        self.assertEqual(self.records()[1:], rebuilt[1:])
        self.requests.clear()
        catalog.update(self.db, self.manifest, {10011}, self.request)
        self.assertEqual(self.requests, ['/web/CardSet/cardList?card_set_id=10011'])

    def test_invalid_set_arguments(self):
        for invalid in ("1001", "-1234", "10012&x", "10012/..", "https://example.com"):
            with self.assertRaises(argparse.ArgumentTypeError):
                catalog.set_id(invalid)
        self.assertEqual(catalog.set_id("10012"), 10012)

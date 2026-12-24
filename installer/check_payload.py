"""Check the release inputs before compiling the installer."""
from pathlib import Path
import re
import sqlite3

root = Path(__file__).resolve().parents[1]
script = (root / "installer/setup.iss").read_text(encoding="utf-8-sig")
allowed = {
    "notes-desktop/release/match-notes.exe",
    "notes-rust/release/swb-pixels.exe",
    "notes-rust/release/matcher.wasm",
    "vcruntime140.dll", "notes-index.sqlite3",
    "THIRD-PARTY-NOTICES.txt", "MicrosoftEdgeWebview2Setup.exe",
}
for name in ("UI", "Worker"):
    value, = re.findall(r'^#define ' + name + r' "([^"]+)"', script, re.M)
    script = script.replace("{#" + name + "}", value)
sources = re.findall(r'^\s*Source:\s*"([^"]+)"', script, re.I | re.M)
if sorted(s.replace(chr(92), "/") for s in sources) != sorted("../build/" + f for f in allowed):
    raise SystemExit("Review unexpected installer files")
ui = root / "match-notes/desktop/ui"
if {p.name for p in ui.iterdir()} != {"app.js", "index.html", "style.css"}:
    raise SystemExit("Review unexpected embedded files")
catalog = root / "build/notes-index.sqlite3"
with sqlite3.connect(catalog.as_uri() + "?mode=ro", uri=True) as db:
    if db.execute("SELECT name FROM sqlite_master WHERE type='table'").fetchall() != [("cards",)]:
        raise SystemExit("Unexpected tables in card catalog")
print("Verified installer inputs, embedded files and card catalog")

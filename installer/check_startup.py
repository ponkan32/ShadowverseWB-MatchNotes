"""Exercise the actual Windows executables without opening a game or user history."""
from pathlib import Path
import argparse
import os
import shutil
import sqlite3
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BUILD = ROOT / "build"
UI = Path("notes-desktop/release/match-notes.exe")
WORKER = Path("notes-rust/release/swb-pixels.exe")
DB = "notes-index.sqlite3"


def check(root, sandbox, *, full=False, expect=0):
    mode = "--check-install" if full else "--check-layout"
    result = subprocess.run([root / UI, mode], cwd=sandbox, timeout=45,
                            env={**os.environ, "LOCALAPPDATA": str(sandbox)})
    if result.returncode != expect:
        raise RuntimeError(f"{root}: {mode} returned {result.returncode}, expected {expect}")
    if (sandbox / "SWB-MatchNotes").exists():
        raise RuntimeError("Startup check accessed match storage")


def exercise(sandbox):
    for folder in ("build", "ドキュメント/任意の 場所"):
        root = sandbox / folder
        for path in (UI, WORKER):
            (root / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(BUILD / path, root / path)
        check(root, sandbox, expect=1)
        if (root / DB).exists():
            raise RuntimeError("Missing DB was silently created")
        with sqlite3.connect(root / DB) as db:
            db.execute("CREATE TABLE cards(id INTEGER PRIMARY KEY,name TEXT,features BLOB)")
            db.execute("INSERT INTO cards VALUES(1,'テスト',zeroblob(1728))")
        db.close()
        check(root, sandbox)
        # The desktop query still succeeds. Only the real worker checks feature length.
        with sqlite3.connect(root / DB) as db:
            db.execute("UPDATE cards SET features=zeroblob(1)")
        db.close()
        check(root, sandbox, expect=1)
        with sqlite3.connect(root / DB) as db:
            db.execute("UPDATE cards SET features=zeroblob(1728)")
        db.close()
        (root / WORKER).rename(root / "absent.exe")
        check(root, sandbox, expect=1)
        print(folder, "startup and three failure paths passed")


def installed(sandbox):
    check(BUILD, sandbox, full=True)
    installer = BUILD / "inno/ISCC.exe"
    subprocess.run([installer, "/Q", "/DIsolatedTest", f"/O{sandbox}",
                    ROOT / "installer/setup.iss"], check=True, timeout=180)
    dest = sandbox / "テスト インストール"
    subprocess.run([sandbox / "ShadowverseWB-MatchNotes-Setup-x64.exe",
                    "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART",
                    "/CHECKONLY=1", f"/DIR={dest}"], check=True, timeout=150)
    for path in (UI, WORKER, DB):
        if (dest / path).read_bytes() != (BUILD / path).read_bytes():
            raise RuntimeError(f"Unexpected installed file: {path}")
    check(dest, sandbox, full=True)
    print("Build and isolated install: desktop, catalog, worker and Japanese OCR passed")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--installed", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="match-notes-") as tmp:
        exercise(Path(tmp))
        if args.installed:
            installed(Path(tmp))

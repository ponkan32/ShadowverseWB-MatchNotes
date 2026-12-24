"""Collect redistributable Rust dependency notices from the locked build."""
import json
from pathlib import Path
import subprocess

packages = {}
for name in ("desktop", "pixels"):
    cmd = ["cargo", "metadata", "--format-version", "1", "--locked",
           "--filter-platform", "x86_64-pc-windows-msvc",
           "--manifest-path", f"match-notes/{name}/Cargo.toml"]
    data = json.loads(subprocess.check_output(cmd))
    for package in data["packages"]:
        if package["source"]:
            packages[package["id"]] = package

texts = {}
with Path("build/THIRD-PARTY-NOTICES.txt").open("w", encoding="utf-8") as out:
    print(Path("LICENSE").read_text(encoding="utf-8"), file=out)
    print("Third-party software notices\n", file=out)
    for key, package in sorted(packages.items()):
        root = Path(package["manifest_path"]).parent
        name = package["name"] + " " + package["version"]
        print(name, package["license"] or "", file=out)
        for f in sorted(root.iterdir()):
            if f.name.lower().startswith(("license", "licence", "notice", "copyright", "copying")) and f.is_file():
                text = f.read_text(encoding="utf-8", errors="replace").strip()
                if text:
                    texts.setdefault(text, []).append(name)
    for text, names in texts.items():
        print("\n---\n", ", ".join(names), "\n", text, file=out)

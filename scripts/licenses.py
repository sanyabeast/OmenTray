"""Collects the licences of every crate in the exe into one file. Run: python scripts/licenses.py <output.txt>"""
import json
import re
import subprocess
import sys
from pathlib import Path

root = Path(__file__).resolve().parent.parent
target = "x86_64-pc-windows-msvc"
tree = subprocess.run(
    ["cargo", "tree", "--target", target, "-e", "normal", "--prefix", "none", "--format", "{p}"],
    cwd=root, check=True, capture_output=True, text=True, encoding="utf8").stdout
used = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--filter-platform", target],
    cwd=root, check=True, capture_output=True, text=True, encoding="utf8").stdout)

texts, missing = {}, []
for package in sorted(meta["packages"], key=lambda p: p["name"]):
    if (package["name"], "v" + package["version"]) not in used or package["name"] == "omentray":
        continue
    folder = Path(package["manifest_path"]).parent
    title = f'{package["name"]} {package["version"]} ({package["license"]})'
    found = [f for f in folder.rglob("*") if f.is_file() and f.suffix.lower() in ("", ".md", ".txt")
             and re.search(r"licen[sc]e|copying|notice|ofl|ufl", f.name, re.I)]
    if not found:
        missing.append(f'{title}  {package["repository"] or ""}')
    for file in found:
        texts.setdefault(file.read_text("utf8", "replace").strip(), []).append(f"{title}, {file.name}")

own = [("Departure Mono", root / "assets/DepartureMono-LICENSE.txt"),
       ("PawnIO.Modules 0.2.12, IntelMSR.bin, https://github.com/namazso/PawnIO.Modules", root / "assets/pawnio/COPYING")]
for title, file in own:
    texts.setdefault(file.read_text("utf8").strip(), []).append(title)

with open(sys.argv[1], "w", encoding="utf8", newline="\n") as out:
    out.write("OmenTray contains or uses the following work of other people.\n")
    # Their texts come with other packages
    for licence, words in (("Apache-2.0", "Apache License"), ("BSL-1.0", "Boost Software License - Version 1.0")):
        group = [m for m in missing if licence in m]
        if group:
            assert any(words in text for text in texts), licence
            out.write(f"\nThese packages do not include a licence text; they are used under {licence}, which is below:\n  " + "\n  ".join(group) + "\n")
    assert all("Apache-2.0" in m or "BSL-1.0" in m for m in missing), missing
    for text, names in texts.items():
        out.write("\n" + "=" * 100 + "\n" + "\n".join(names) + "\n" + "-" * 100 + "\n" + text + "\n")
print(len(texts), "texts,", len(missing), "packages without a text:", *missing, sep="\n  ")

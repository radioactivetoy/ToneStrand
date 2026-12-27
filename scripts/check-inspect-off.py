#!/usr/bin/env python3
"""The `inspect` feature (docs/INSPECTION.md) lets another program click and type in the window. It is for test builds only:
no release or packaging file may switch it on, and it must not be a default feature. CI runs this; run it from anywhere:
python3 scripts/check-inspect-off.py"""
import os
import re
import subprocess
import sys

ROOT = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True, cwd=os.path.dirname(os.path.abspath(__file__))).strip()
tracked = subprocess.check_output(["git", "ls-files"], text=True, cwd=ROOT).split("\n")

# Files that build what people download. ci.yml (which builds the feature once, to keep it compiling) and this
# check itself are not among them.
release_like = [
    f
    for f in tracked
    if f
    and (
        f == ".github/workflows/release.yml"
        or f.startswith(("packaging/", "installer/", "android/"))
        or re.fullmatch(r"\.github/workflows/(?!ci\.yml|audit\.yml).*\.ya?ml", f)
    )
    and not f.endswith((".png", ".ico", ".jpg", ".svg", ".lock"))
]
bad = []
for f in release_like:
    try:
        text = open(os.path.join(ROOT, f), encoding="utf-8").read()
    except (UnicodeDecodeError, FileNotFoundError, IsADirectoryError):
        continue
    for n, line in enumerate(text.splitlines(), 1):
        if re.search(r"\binspect\b|--all-features|TONESTRAND_INSPECT", line):
            bad.append(f"{f}:{n}: {line.strip()}")

# Never a default feature, and never switched on by another crate in the workspace.
manifest = open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8").read()
if re.search(r"^default\s*=.*inspect", manifest, re.M):
    bad.append("Cargo.toml: `inspect` is in the default features")
for f in tracked:
    if f.endswith("Cargo.toml") and f != "Cargo.toml":
        text = open(os.path.join(ROOT, f), encoding="utf-8").read()
        if re.search(r"tonestrand\b[^\n]*features[^\n]*inspect", text):
            bad.append(f"{f}: enables the app's `inspect` feature")

if bad:
    print("The `inspect` feature is for test builds only, but is switched on here:")
    print("\n".join("  " + b for b in bad))
    sys.exit(1)
print(f"inspect is off in {len(release_like)} release and packaging files and in the default features")

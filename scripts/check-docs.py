#!/usr/bin/env python3
"""Documentation checks: every relative link in a Markdown file points at a file or folder that exists, and a `#anchor`
points at a heading in that file. Links to other sites are not followed. Run from anywhere: python3 scripts/check-docs.py"""
import os
import re
import subprocess
import sys

ROOT = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True, cwd=os.path.dirname(os.path.abspath(__file__))).strip()
files = subprocess.check_output(["git", "ls-files", "*.md"], text=True, cwd=ROOT).split()
LINK = re.compile(r"\[[^\]]*\]\(([^)\s]+)(?:\s+\"[^\"]*\")?\)")
FENCE = re.compile(r"^\s*(```|~~~)")


def slug(heading):
    h = re.sub(r"[`*_]|<[^>]+>", "", heading.strip().lower())
    h = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", h)
    h = re.sub(r"[^\w\- ]", "", h)
    return h.replace(" ", "-")


def anchors(path):
    out, fenced = set(), False
    for line in open(path, encoding="utf-8"):
        if FENCE.match(line):
            fenced = not fenced
        elif not fenced and line.startswith("#"):
            out.add(slug(line.lstrip("#")))
    return out


bad = []
for rel in files:
    path = os.path.join(ROOT, rel)
    fenced = False
    for n, line in enumerate(open(path, encoding="utf-8"), 1):
        if FENCE.match(line):
            fenced = not fenced
        if fenced:
            continue
        line = re.sub(r"`[^`]*`", "", line)
        for target in LINK.findall(line):
            if re.match(r"^[a-z][a-z0-9+.-]*:", target) or target.startswith("#") and False:
                continue
            dest, _, frag = target.partition("#")
            dest_path = path if dest == "" else os.path.normpath(os.path.join(os.path.dirname(path), dest))
            if not os.path.exists(dest_path):
                bad.append(f"{rel}:{n}: {target}: no such file")
            elif frag and dest_path.endswith(".md") and os.path.isfile(dest_path) and frag.lower() not in anchors(dest_path):
                bad.append(f"{rel}:{n}: {target}: no such heading")
print("\n".join(bad) if bad else f"{len(files)} Markdown files: links ok")
sys.exit(1 if bad else 0)

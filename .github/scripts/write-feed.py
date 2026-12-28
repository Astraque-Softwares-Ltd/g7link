#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes a channel's feed (desktop/app/src/feed.rs) for a published release:
its version, name, notes page, what's new in a few short lines, and each file
with its download address and the SHA-256 from the release's SHA256SUMS.txt.
Only files the sums list are in it, so the apps never get a file without a
hash to check.

    write-feed.py <stable|nightly> <tag> <name> <out.json>

Reads the release with `gh` (GH_TOKEN, GITHUB_REPOSITORY)."""

import json
import os
import re
import subprocess
import sys

SCHEMA = 1
# What the apps list when they offer the update: the most lines, and how long one is.
MOST_NEWS = 5
LONGEST_NEWS = 90
KINDS = {"changed": "changed", "removed": "changed", "fixed": "fixed"}


def gh(*args: str) -> str:
    return subprocess.check_output(["gh", *args, "--repo", os.environ["GITHUB_REPOSITORY"]], text=True)


def headline(point: str) -> str:
    """What a point says first, without Markdown: its words in bold, or its first sentence."""
    bold = re.match(r"\*\*(.+?)\*\*", point)
    text = bold.group(1) if bold else point.split(". ", 1)[0]
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = " ".join(re.sub(r"[`*]", "", text).split()).rstrip(".,:;")
    if len(text) > LONGEST_NEWS:
        text = text[:LONGEST_NEWS].rsplit(" ", 1)[0].rstrip(".,:;") + "…"
    return text


def news(notes: str) -> list[dict[str, str]]:
    """The release's notes as a few short lines (desktop/app/src/updater/news.rs picks
    this version's own the same way). The first of what's new, what changed and what's
    fixed are always among them."""
    kind = "added"
    points: list[tuple[str, str]] = []
    in_point = False
    for line in notes.splitlines():
        if line.startswith("#"):
            kind = KINDS.get(line.lstrip("#").strip().lower(), "added")
            in_point = False
        elif line.startswith(("- ", "* ")):
            points.append((kind, line[2:].strip()))
            in_point = True
        elif in_point and line.startswith(" ") and not line.lstrip().startswith("- "):
            points[-1] = (points[-1][0], f"{points[-1][1]} {line.strip()}")
        else:
            in_point = False
    lines = [{"kind": k, "text": headline(p)} for k, p in points]
    lines = [line for line in lines if line["text"]]
    kinds = [line["kind"] for line in lines]
    picked = [kinds.index(k) for k in ("added", "changed", "fixed") if k in kinds]
    picked += [i for i in range(len(lines)) if i not in picked][: MOST_NEWS - len(picked)]
    return [lines[i] for i in sorted(picked)]


def main() -> None:
    channel, tag, name, out = sys.argv[1:5]
    if channel not in ("stable", "nightly"):
        sys.exit(f"unknown channel {channel}")
    version = tag.removeprefix("v")
    nightly = re.fullmatch(r"\d+\.\d+\.\d+-nightly\.\d+", version)
    if (channel == "nightly") != bool(nightly) or not re.fullmatch(r"\d+\.\d+\.\d+(-nightly\.\d+)?", version):
        sys.exit(f"{tag} isn't a {channel} build")
    release = json.loads(gh("release", "view", tag, "--json", "url,publishedAt,assets,isDraft,body"))
    if release["isDraft"]:
        sys.exit(f"{tag} isn't published")
    sums_text = gh("release", "download", tag, "--pattern", "SHA256SUMS.txt", "--output", "-")
    sums = {}
    for line in sums_text.splitlines():
        parts = line.split()
        if len(parts) == 2 and re.fullmatch(r"[0-9a-f]{64}", parts[0]):
            sums[parts[1].lstrip("*")] = parts[0]
    prefix = f"https://github.com/{os.environ['GITHUB_REPOSITORY']}/releases/download/"
    files = [
        {"name": a["name"], "url": a["url"], "sha256": sums[a["name"]], "size": a["size"]}
        for a in release["assets"]
        if a["name"] in sums and a["url"].startswith(prefix)
    ]
    if not files:
        sys.exit(f"{tag} has no files listed in its sums")
    feed = {
        "schema": SCHEMA,
        "channel": channel,
        "version": version,
        "name": name or None,
        "published": release["publishedAt"],
        "notes": release["url"],
        "news": news(release["body"]),
        "files": sorted(files, key=lambda f: f["name"]),
    }
    with open(out, "w", encoding="utf-8") as f:
        json.dump(feed, f, indent=2)
        f.write("\n")
    print(json.dumps(feed, indent=2))


if __name__ == "__main__":
    main()

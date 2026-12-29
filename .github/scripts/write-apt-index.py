#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Makes a release an apt source: writes `Packages`, which lists its .deb files,
and `Release`, which has the hash of `Packages` and is what gets signed.

They're files of the release themselves. GitHub's address for the latest release
always leads to the one published last, so apt finds a new version as soon as it's
published. The packages are listed by their release's own address, which stays the
same when a newer one follows.

    write-apt-index.py <tag> <folder with the .deb files> <out folder>
"""

import email.utils
import hashlib
import pathlib
import re
import subprocess
import sys
import time


def fields(deb):
    """The package's own control fields, as dpkg wants them listed."""
    text = subprocess.run(["dpkg-deb", "-f", str(deb)], check=True, capture_output=True, text=True).stdout
    return text.strip("\n")


def hashes(path):
    data = path.read_bytes()
    return len(data), hashlib.sha256(data).hexdigest()


def packages(tag, debs):
    entries = []
    for deb in debs:
        size, sha256 = hashes(deb)
        entries.append(
            f"{fields(deb)}\nFilename: download/{tag}/{deb.name}\nSize: {size}\nSHA256: {sha256}\n"
        )
    return "\n".join(entries)


def release(index, architectures, when):
    size, sha256 = len(index), hashlib.sha256(index).hexdigest()
    return (
        "Origin: G7 Link\n"
        "Label: G7 Link\n"
        # What the package's source calls it: apt warns at each update when they differ.
        "Suite: latest/download/\n"
        "Description: G7 Link for Debian, Ubuntu and what's based on them\n"
        f"Architectures: {' '.join(architectures)}\n"
        f"Date: {email.utils.formatdate(when, usegmt=True)}\n"
        "SHA256:\n"
        f" {sha256} {size} Packages\n"
    )


def main():
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    tag, folder, out = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag):
        sys.exit(f"{tag} isn't a release tag")
    debs = sorted(folder.glob("g7link_*.deb"))
    if not debs:
        sys.exit(f"no .deb files in {folder}")
    index = packages(tag, debs).encode()
    architectures = sorted({deb.stem.rsplit("_", 1)[1] for deb in debs})
    out.mkdir(parents=True, exist_ok=True)
    (out / "Packages").write_bytes(index)
    (out / "Release").write_text(release(index, architectures, time.time()))


if __name__ == "__main__":
    main()

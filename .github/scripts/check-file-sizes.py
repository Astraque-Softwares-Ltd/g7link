# SPDX-License-Identifier: GPL-3.0-or-later
"""Fails if a hand-written source file is longer than LIMIT lines (CONTRIBUTING.md): split it by
topic. A file in KNOWN is longer than that already; it may shrink, never grow, and leaves the list
once it fits."""
import subprocess
import sys

LIMIT = 1000
KINDS = (".rs", ".kt", ".java", ".qml", ".js", ".cpp", ".h", ".hpp", ".py", ".sh")
SKIPPED = "third_party/"
SCREENS = "android/app/src/main/kotlin/app/g7link/android/ui"
KNOWN = {
    # One composable each, with state its parts share: they need a state holder, not a move.
    f"{SCREENS}/agents/AgentThreadScreen.kt": 1669,
    f"{SCREENS}/remote/PcMirrorView.kt": 1209,
}


def problems(sizes, known=KNOWN):
    """What's wrong with these files, given as path to number of lines."""
    found = []
    for path, lines in sorted(sizes.items()):
        allowed = known.get(path, LIMIT)
        if lines > allowed:
            found.append(f"{path} has {lines} lines, more than {allowed}: split it by topic")
        elif path in known and lines <= LIMIT:
            found.append(f"{path} fits now: take it out of KNOWN in {__file__}")
    found += [f"{path} is gone: take it out of KNOWN in {__file__}" for path in known if path not in sizes]
    return found


def tracked():
    listed = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True, text=True)
    sizes = {}
    for path in listed.stdout.split("\0"):
        if path.endswith(KINDS) and not path.startswith(SKIPPED):
            with open(path, "rb") as file:
                sizes[path] = sum(1 for _ in file)
    return sizes


def self_test():
    known = {"old.rs": 1500, "done.rs": 1200, "gone.rs": 1100}
    sizes = {"new.rs": 1000, "long.rs": 1001, "old.rs": 1501, "done.rs": 900}
    said = [problem.split()[0] for problem in problems(sizes, known)]
    assert said == ["done.rs", "long.rs", "old.rs", "gone.rs"], said


if __name__ == "__main__":
    self_test()
    found = problems(tracked())
    print("\n".join(found) or f"Every source file has at most {LIMIT} lines, or is a known exception.")
    sys.exit(bool(found))

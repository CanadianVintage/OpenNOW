#!/usr/bin/env python3
"""Print download URLs, best first and one per line, for the newest Armbian
image for a board that is Debian trixie, minimal variant, on one of the given
kernel branches.

Usage: pick-armbian-image.py <all-images.json> [board] [branches]
The board is Armbian's board name, such as orangepi5-max (the default),
orangepi5 or orangepi5-plus. branches is a comma-separated list in order of
preference (default "current"): the first branch that has an image wins. Some
boards, the Orange Pi 5 Max among them, only get "edge" and "vendor" images.

Reads Armbian's all-images.json. Matches on the image file name so it does not
depend on the exact JSON field names, which Armbian has changed over time. The
matching entry is printed to stderr so a failed download can be diagnosed from
the build log. Besides the .img.xz link itself, any other link in the same entry
(such as a mirror redirect) is offered as a fallback.
"""
import json
import re
import sys

BOARD = sys.argv[2] if len(sys.argv) > 2 else "orangepi5-max"
BRANCHES = [b for b in (sys.argv[3] if len(sys.argv) > 3 else "current").split(",") if b]


def pattern(branch):
    # Armbian capitalises the board name in file names (Orangepi5, Orangepi5-max).
    # The underscores on both sides keep orangepi5 from matching orangepi5-max.
    return re.compile(
        # Community-supported boards (the Orange Pi 5 Max) are published as
        # Armbian_community_<version>-trunk.<n>_..., from GitHub releases.
        rf"Armbian_(?:community_)?(?P<version>[0-9][0-9A-Za-z.-]*)_{re.escape(BOARD)}_trixie_{re.escape(branch)}_[0-9.]+_minimal\.img\.xz$",
        re.IGNORECASE,
    )


PATTERN = pattern(BRANCHES[0])


def entries(node):
    """Yield every dict in the JSON tree that directly holds a matching URL."""
    if isinstance(node, dict):
        if any(isinstance(v, str) and PATTERN.search(v) for v in node.values()):
            yield node
        for value in node.values():
            yield from entries(value)
    elif isinstance(node, list):
        for value in node:
            yield from entries(value)


def version_key(entry):
    for value in entry.values():
        if isinstance(value, str):
            match = PATTERN.search(value)
            if match:
                return tuple(int(p) for p in re.split(r"[^0-9]+", match["version"]) if p)
    return ()


def candidates(entry):
    links = [v for v in entry.values() if isinstance(v, str) and v.startswith("https://")]
    images = [v for v in links if PATTERN.search(v)]
    others = [v for v in links if v not in images
              and not re.search(r"\.(asc|sha|torrent|txt|json|png|jpg)$", v)]
    return images + others


def main():
    global PATTERN
    with open(sys.argv[1], encoding="utf-8") as handle:
        data = json.load(handle)
    found = []
    for branch in BRANCHES:
        PATTERN = pattern(branch)
        found = list(entries(data))
        if found:
            print(f"Using the trixie/{branch}/minimal {BOARD} image", file=sys.stderr)
            break
        print(f"No trixie/{branch}/minimal {BOARD} image in all-images.json", file=sys.stderr)
    if not found:
        sys.exit(1)
    newest = max(found, key=version_key)
    print("Selected Armbian entry:\n" + json.dumps(newest, indent=2), file=sys.stderr)
    for url in candidates(newest):
        print(url)


if __name__ == "__main__":
    main()

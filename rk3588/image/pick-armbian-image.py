#!/usr/bin/env python3
"""Print download URLs, best first and one per line, for the newest Armbian
Orange Pi 5 Plus image that is Debian trixie, mainline "current" kernel,
minimal variant.

Reads Armbian's all-images.json. Matches on the image file name so it does not
depend on the exact JSON field names, which Armbian has changed over time. The
matching entry is printed to stderr so a failed download can be diagnosed from
the build log. Besides the .img.xz link itself, any other link in the same entry
(such as a mirror redirect) is offered as a fallback.
"""
import json
import re
import sys

PATTERN = re.compile(
    r"Armbian_(?P<version>[0-9][0-9.]*)_Orangepi5-plus_trixie_current_[0-9.]+_minimal\.img\.xz$"
)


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
                return tuple(int(p) for p in match["version"].split(".") if p.isdigit())
    return ()


def candidates(entry):
    links = [v for v in entry.values() if isinstance(v, str) and v.startswith("https://")]
    images = [v for v in links if PATTERN.search(v)]
    others = [v for v in links if v not in images
              and not re.search(r"\.(asc|sha|torrent|txt|json|png|jpg)$", v)]
    return images + others


def main():
    with open(sys.argv[1], encoding="utf-8") as handle:
        data = json.load(handle)
    found = list(entries(data))
    if not found:
        print("No trixie/current/minimal Orange Pi 5 Plus image in all-images.json", file=sys.stderr)
        sys.exit(1)
    newest = max(found, key=version_key)
    print("Selected Armbian entry:\n" + json.dumps(newest, indent=2), file=sys.stderr)
    for url in candidates(newest):
        print(url)


if __name__ == "__main__":
    main()

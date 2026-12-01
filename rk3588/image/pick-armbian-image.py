#!/usr/bin/env python3
"""Print the download URL of the newest Armbian Orange Pi 5 Plus image that is
Debian trixie, mainline "current" kernel, minimal variant.

Reads Armbian's all-images.json. Matches on the image file name so it does not
depend on the exact JSON field names, which Armbian has changed over time.
"""
import json
import re
import sys

PATTERN = re.compile(
    r"/Armbian_(?P<version>[0-9][0-9.]*)_Orangepi5-plus_trixie_current_[0-9.]+_minimal\.img\.xz$"
)


def urls(node):
    if isinstance(node, dict):
        for value in node.values():
            yield from urls(value)
    elif isinstance(node, list):
        for value in node:
            yield from urls(value)
    elif isinstance(node, str) and node.startswith("https://"):
        yield node


def version_key(version):
    return tuple(int(part) for part in version.split(".") if part.isdigit())


def main():
    with open(sys.argv[1], encoding="utf-8") as handle:
        data = json.load(handle)
    matches = {}
    for url in urls(data):
        match = PATTERN.search(url)
        if match:
            matches[url] = version_key(match["version"])
    if not matches:
        boards = sorted({u for u in urls(data) if "Orangepi5-plus" in u})
        print("No trixie/current/minimal image found. Orange Pi 5 Plus images:", file=sys.stderr)
        for url in boards:
            print("  " + url, file=sys.stderr)
        sys.exit(1)
    print(max(matches, key=matches.get))


if __name__ == "__main__":
    main()

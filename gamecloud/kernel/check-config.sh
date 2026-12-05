#!/bin/bash
# Checks that every option the GameCloud config asks for took effect.
#
# Kconfig quietly ignores an option whose dependencies are missing, or one
# that is misspelt. This compares what config/*.config asked for with the
# final .config and fails on any difference, so nothing is left to chance.
#
# Usage: check-config.sh <final .config> <fragment>...
set -euo pipefail

final=${1:?usage: check-config.sh <final .config> <fragment>...}
shift

awk '
  # Normalise one line to "NAME VALUE"; "is not set" and "=n" both mean n.
  function norm(line,   m) {
    if (match(line, /^# CONFIG_[A-Za-z0-9_]+ is not set/)) {
      split(line, m, " "); return substr(m[2], 8) " n"
    }
    if (match(line, /^CONFIG_[A-Za-z0-9_]+=/)) {
      eq = index(line, "="); return substr(line, 8, eq - 8) " " substr(line, eq + 1)
    }
    return ""
  }
  FNR == 1 { file++ }
  {
    kv = norm($0); if (kv == "") next
    split(kv, p, " "); name = p[1]; value = substr(kv, length(name) + 2)
    if (file == 1) { got[name] = value; next }
    # Later fragments override earlier ones, as they do when configuring.
    want[name] = value; from[name] = FILENAME
  }
  END {
    bad = 0
    for (name in want) {
      have = (name in got) ? got[name] : "n"
      if (have != want[name]) {
        printf "CONFIG_%s: asked for %s, got %s (%s)\n", name, want[name], have, from[name]
        bad++
      }
    }
    if (bad) { printf "%d option(s) did not take effect\n", bad; exit 1 }
    print "All requested options took effect."
  }
' "$final" "$@"

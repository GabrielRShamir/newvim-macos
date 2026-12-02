#!/bin/bash
# Launch a NewVim binary, capture ONLY its window to a PNG, and quit it.
# Usage: scripts/dev/shot.sh <out.png> <settle-seconds> <binary> [args...]
# Use `--user-data-dir <dir>` among the args to keep test runs away from real settings.
out="$1"; settle="$2"; shift 2
here="$(cd "$(dirname "$0")" && pwd)"
"$@" > /tmp/newvim-shot.log 2>&1 &
pid=$!
sleep "$settle"
wid="$(swift "$here/winid.swift" "$pid" 2>/dev/null)"
if [ -n "$wid" ]; then screencapture -x -o -l "$wid" "$out" && echo "captured window $wid -> $out"; else echo "no window found for pid $pid"; fi
kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
grep -iE "panicked" /tmp/newvim-shot.log | head -5

#!/usr/bin/env bash
# Measure a NewVim binary: file size, stripped size, and idle memory after launch.
# Usage: scripts/measure.sh [path-to-binary [app args...]]   (default: target/release/newvim)
# Pass `--user-data-dir DIR` after the binary to measure with a fixed, throwaway profile.
# Prints one line of `key=value` pairs so results can be pasted into docs/measurements.md
# and compared against the budgets there. macOS and Linux.
set -euo pipefail
bin="${1:-target/release/newvim}"
shift || true
settle="${SETTLE_SECONDS:-10}"

size() { wc -c < "$1" | tr -d ' '; }
mb() { awk -v b="$1" 'BEGIN { printf "%.1f", b / 1048576 }'; }

stripped="$(mktemp)"
trap 'rm -f "$stripped"' EXIT
cp "$bin" "$stripped"
strip "$stripped" 2>/dev/null || true

"$bin" "$@" >/dev/null 2>&1 &
pid=$!
sleep "$settle"
rss_kb="$(ps -o rss= -p "$pid" | tr -d ' ')"
footprint_mb="n/a"
if command -v footprint >/dev/null 2>&1; then # macOS: what Activity Monitor shows
  footprint_mb="$(footprint -p "$pid" 2>/dev/null | awk '/phys_footprint:/ { print $2; exit }')"
fi
kill "$pid" 2>/dev/null || true
wait "$pid" 2>/dev/null || true

echo "binary_mb=$(mb "$(size "$bin")") stripped_mb=$(mb "$(size "$stripped")")" \
  "idle_rss_mb=$(mb "$((rss_kb * 1024))") idle_footprint_mb=${footprint_mb:-n/a}"

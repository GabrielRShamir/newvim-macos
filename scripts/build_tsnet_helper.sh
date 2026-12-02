#!/usr/bin/env bash
# Builds the opt-in newvim-tsnet helper (ADR 0005). Never part of `cargo build`.
#
#   scripts/build_tsnet_helper.sh                 # this machine
#   GOOS=linux GOARCH=amd64 scripts/build_tsnet_helper.sh
#   GOOS=windows GOARCH=arm64 scripts/build_tsnet_helper.sh
#
# Output: target/helpers/<goos>-<goarch>/newvim-tsnet[.exe]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
command -v go >/dev/null || { echo "go is not installed: https://go.dev/dl/" >&2; exit 1; }

goos="${GOOS:-$(go env GOOS)}"
goarch="${GOARCH:-$(go env GOARCH)}"
ext=""
[[ "$goos" == windows ]] && ext=".exe"
out="$root/target/helpers/$goos-$goarch/newvim-tsnet$ext"

cd "$root/helpers/newvim-tsnet"
# CGO off so every target cross-compiles from any host with only the Go toolchain.
CGO_ENABLED=0 GOOS="$goos" GOARCH="$goarch" \
  go build -trimpath -ldflags "-s -w" -o "$out" .
echo "$out ($(wc -c < "$out" | tr -d ' ') bytes)"

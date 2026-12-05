#!/usr/bin/env bash
# Usage: scripts/build_remote_server.sh [RUST_TARGET]
# An explicit target builds only that target and fails if its toolchain is missing.
set -euo pipefail

cd "$(dirname "$0")/.."
target_dir="$PWD/target/remote_server"
host="$(rustc -vV | sed -n 's/^host: //p')"
channel="$(tr -d '[:space:]' < crates/newvim/RELEASE_CHANNEL)"
export ZED_RELEASE_CHANNEL="${ZED_RELEASE_CHANNEL:-$channel}"

binary_name=newvim-remote-server
version=""
if (( $# > 1 )); then
    echo "Usage: $0 [RUST_TARGET]" >&2
    exit 2
fi

report() {
    local target="$1" binary="$2" os arch output
    arch="${target%%-*}"
    case "$target" in
        *-apple-darwin) os=macos ;;
        *-linux-*) os=linux ;;
        *-windows-msvc) os=windows ;;
        *) echo "Unsupported server target: $target" >&2; return 2 ;;
    esac
    if [[ -n "$version" ]]; then
        cp "$target_dir/$target/release/$binary" "$target_dir/$target/$binary_name-$ZED_RELEASE_CHANNEL-$version${binary#"$binary_name"}"
    fi
    mkdir -p "$target_dir/dist"
    output="$target_dir/dist/$binary_name-$os-$arch"
    if [[ "$os" == windows ]]; then
        # SSH extraction expects this exact root entry, not the Cargo binary name.
        python3 - "$target_dir/$target/release/$binary" "$output.zip" <<'PYZIP'
import sys
import zipfile
with zipfile.ZipFile(sys.argv[2], "w", zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    archive.write(sys.argv[1], "remote_server.exe")
PYZIP
        output="$output.zip"
    else
        gzip -n -9 -c "$target_dir/$target/release/$binary" > "$output.gz"
        output="$output.gz"
    fi
    printf '%s (%s bytes)\n' "$output" "$(wc -c < "$output" | tr -d '[:space:]')"
}

if (( $# == 1 )); then
    target="$1"
    case "$target" in
        x86_64-apple-darwin|aarch64-apple-darwin|x86_64-unknown-linux-musl|aarch64-unknown-linux-musl|x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu)
            binary="$binary_name" ;;
        x86_64-pc-windows-msvc|aarch64-pc-windows-msvc)
            binary="$binary_name.exe" ;;
        *) echo "Unsupported server target: $target" >&2; exit 2 ;;
    esac
    cargo build --release --locked -p remote_server --target-dir "$target_dir" --target "$target"
    report "$target" "$binary"
    exit 0
fi

case "$host" in
    *-windows-*) host_binary="$binary_name.exe" ;;
    *) host_binary="$binary_name" ;;
esac
cargo build --release --locked -p remote_server --target-dir "$target_dir" --target "$host"
version="$("$target_dir/$host/release/$host_binary" version)"
report "$host" "$host_binary"
for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    [[ "$target" != "$host" ]] || continue
    rust_libdir="$(rustc --print target-libdir --target "$target")"
    if ! compgen -G "$rust_libdir/libstd-*.rlib" >/dev/null; then
        printf 'Skipping %s (Rust target is not installed)\n' "$target"
        continue
    fi

    if command -v cargo-zigbuild >/dev/null && command -v zig >/dev/null; then
        build=zigbuild
    else
        linker_var="CARGO_TARGET_${target//-/_}_LINKER"
        linker_var="$(printf '%s' "$linker_var" | tr '[:lower:]' '[:upper:]')"
        arch="${target%%-*}"
        if command -v "${!linker_var:-${arch}-linux-musl-gcc}" >/dev/null; then
            export "$linker_var=${!linker_var:-${arch}-linux-musl-gcc}"
        elif [[ "$host" != "$arch"-unknown-linux-* ]] || ! command -v musl-gcc >/dev/null; then
            printf 'Skipping %s (install cargo-zigbuild with Zig or a musl linker)\n' "$target"
            continue
        else
            export "$linker_var=musl-gcc"
        fi
        build=build
    fi

    cargo "$build" --release --locked -p remote_server --target-dir "$target_dir" --target "$target"
    report "$target" "$binary_name"
done

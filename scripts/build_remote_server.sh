#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."
target_dir="$PWD/target/remote_server"
host="$(rustc -vV | sed -n 's/^host: //p')"
channel="$(tr -d '[:space:]' < crates/newvim/RELEASE_CHANNEL)"
export ZED_RELEASE_CHANNEL="${ZED_RELEASE_CHANNEL:-$channel}"

binary_name=newvim-remote-server
case "$host" in
    *-windows-*) host_binary="$binary_name.exe" ;;
    *) host_binary="$binary_name" ;;
esac

cargo build --release --locked -p remote_server --target-dir "$target_dir" --target "$host"
version="$("$target_dir/$host/release/$host_binary" version)"

report() {
    local target="$1" binary="$2" suffix="${3:-}"
    local output="$target_dir/$target/$binary_name-$ZED_RELEASE_CHANNEL-$version$suffix"
    cp "$target_dir/$target/release/$binary" "$output"
    printf '%s (%s bytes)\n' "$output" "$(wc -c < "$output" | tr -d '[:space:]')"
    # The archive NewVim copies to a device: put it in <data dir>/remote_servers.
    case "$target" in
        *-apple-darwin) os=macos ;;
        *-linux-*) os=linux ;;
        *) return 0 ;; # shortcut: no Windows .zip, add when a Windows host is needed
    esac
    mkdir -p "$target_dir/dist"
    gzip -9 -c "$output" > "$target_dir/dist/$binary_name-$os-${target%%-*}.gz"
    printf '%s\n' "$target_dir/dist/$binary_name-$os-${target%%-*}.gz"
}

report "$host" "$host_binary" "${host_binary#"$binary_name"}"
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

#!/usr/bin/env bash
# Usage: scripts/build_remote_server.sh [--out-dir DIR] [--meta-out FILE] [--smoke-test] [RUST_TARGET]
# An explicit target builds only that target and fails if its toolchain is missing.
set -euo pipefail

usage() {
    echo "Usage: $0 [--out-dir DIR] [--meta-out FILE] [--smoke-test] [RUST_TARGET]" >&2
}

out_dir="${REMOTE_SERVER_OUT_DIR:-}"
meta_out=""
smoke_test=false
positional=()

while (( $# > 0 )); do
    case "$1" in
        --out-dir)
            if (( $# < 2 )) || [[ -z "$2" ]]; then
                usage
                exit 2
            fi
            out_dir="$2"
            shift 2
            ;;
        --meta-out)
            if (( $# < 2 )) || [[ -z "$2" ]]; then
                usage
                exit 2
            fi
            meta_out="$2"
            shift 2
            ;;
        --smoke-test)
            smoke_test=true
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        -*)
            echo "Unknown option: $1" >&2
            usage
            exit 2
            ;;
        *)
            positional+=("$1")
            shift
            ;;
    esac
done

if (( ${#positional[@]} > 1 )); then
    usage
    exit 2
fi

if [[ -n "$meta_out" && ${#positional[@]} -ne 1 ]]; then
    echo "--meta-out requires an explicit RUST_TARGET" >&2
    exit 2
fi

if [[ "$smoke_test" == true && ${#positional[@]} -ne 1 ]]; then
    echo "--smoke-test requires an explicit RUST_TARGET" >&2
    exit 2
fi

# Resolve relative paths before changing to the repository root.
resolve_path() {
    local p="$1"
    if [[ "$p" == /* ]]; then
        printf '%s\n' "$p"
    else
        printf '%s/%s\n' "$PWD" "$p"
    fi
}

if [[ -n "$out_dir" ]]; then
    out_dir="$(resolve_path "$out_dir")"
fi
if [[ -n "$meta_out" ]]; then
    meta_out="$(resolve_path "$meta_out")"
fi

cd "$(dirname "$0")/.."
target_dir="$PWD/target/remote_server"
out_dir="${out_dir:-$target_dir/dist}"
host="$(rustc -vV | sed -n 's/^host: //p' | tr -d '\r')"
channel="$(tr -d '[:space:]' < crates/newvim/RELEASE_CHANNEL)"
export ZED_RELEASE_CHANNEL="${ZED_RELEASE_CHANNEL:-$channel}"

app_version=""
if [[ -f crates/newvim/Cargo.toml ]]; then
    app_version="$(sed -n 's/^version = "\(.*\)"/\1/p' crates/newvim/Cargo.toml | head -1 | tr -d '\r')"
fi

commit_sha=""
if command -v git >/dev/null 2>&1 && git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    commit_sha="$(git rev-parse HEAD | tr -d '\r')"
fi

expected_server_version="${EXPECTED_SERVER_VERSION:-}"
if [[ -z "$expected_server_version" ]]; then
    case "$ZED_RELEASE_CHANNEL" in
        dev|nightly)
            expected_server_version="${commit_sha:-$app_version}"
            ;;
        *)
            expected_server_version="$app_version"
            ;;
    esac
fi

find_python() {
    local candidate
    for candidate in python3 python; do
        if command -v "$candidate" >/dev/null 2>&1 \
            && "$candidate" -c 'import hashlib, json, shutil, zipfile' >/dev/null 2>&1; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    echo "Python 3 with standard library is required" >&2
    return 1
}

binary_name=newvim-remote-server
version=""
reported_version=""

report() {
    local target="$1" binary="$2" os arch output filename built_path py
    arch="${target%%-*}"
    case "$target" in
        *-apple-darwin) os=macos ;;
        *-linux-*) os=linux ;;
        *-windows-msvc) os=windows ;;
        *) echo "Unsupported server target: $target" >&2; return 2 ;;
    esac
    built_path="$target_dir/$target/release/$binary"
    if [[ -n "$version" ]]; then
        cp "$built_path" "$target_dir/$target/$binary_name-$ZED_RELEASE_CHANNEL-$version${binary#"$binary_name"}"
    fi
    mkdir -p "$out_dir"
    output="$out_dir/$binary_name-$os-$arch"
    if [[ "$os" == windows ]]; then
        py="$(find_python)"
        # SSH extraction expects this exact root entry, not the Cargo binary name.
        "$py" - "$built_path" "$output.zip" <<'PYZIP'
import shutil
import sys
import zipfile

src, dst = sys.argv[1], sys.argv[2]
info = zipfile.ZipInfo("remote_server.exe", date_time=(2020, 1, 1, 0, 0, 0))
info.compress_type = zipfile.ZIP_DEFLATED
with zipfile.ZipFile(dst, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as archive:
    with open(src, "rb") as src_file, archive.open(info, "w") as dst_file:
        shutil.copyfileobj(src_file, dst_file)
PYZIP
        output="$output.zip"
    else
        gzip -n -9 -c "$built_path" > "$output.gz"
        output="$output.gz"
    fi
    filename="$(basename "$output")"
    if [[ -n "$meta_out" ]]; then
        py="$(find_python)"
        mkdir -p "$(dirname "$meta_out")"
        "$py" - "$output" "$meta_out" "$target" "$os" "$arch" "$filename" \
            "$ZED_RELEASE_CHANNEL" "$app_version" "$commit_sha" \
            "${reported_version:-$expected_server_version}" "$smoke_test" <<'PYMETA'
import hashlib
import json
import os
import sys

(
    archive_path,
    meta_path,
    target,
    os_name,
    arch,
    filename,
    channel,
    app_version,
    commit_sha,
    server_version,
    smoke_tested,
) = sys.argv[1:]

digest = hashlib.sha256()
with open(archive_path, "rb") as handle:
    for chunk in iter(lambda: handle.read(1024 * 1024), b""):
        digest.update(chunk)

metadata = {
    "schema_version": 1,
    "target": target,
    "os": os_name,
    "arch": arch,
    "filename": filename,
    "sha256": digest.hexdigest(),
    "size_bytes": os.path.getsize(archive_path),
    "channel": channel,
    "app_version": app_version,
    "commit": commit_sha,
    "server_version": server_version,
    "smoke_tested": smoke_tested == "true",
}
with open(meta_path, "w", encoding="utf-8") as handle:
    json.dump(metadata, handle, indent=2, sort_keys=True)
    handle.write("\n")
PYMETA
    fi
    printf '%s (%s bytes)\n' "$output" "$(wc -c < "$output" | tr -d '[:space:]')"
}

if (( ${#positional[@]} == 1 )); then
    target="${positional[0]}"
    case "$target" in
        x86_64-apple-darwin|aarch64-apple-darwin|x86_64-unknown-linux-musl|aarch64-unknown-linux-musl|x86_64-unknown-linux-gnu|aarch64-unknown-linux-gnu)
            binary="$binary_name" ;;
        x86_64-pc-windows-msvc|aarch64-pc-windows-msvc)
            binary="$binary_name.exe" ;;
        *) echo "Unsupported server target: $target" >&2; exit 2 ;;
    esac
    if [[ "$smoke_test" == true && "$target" != "$host" ]]; then
        echo "Refusing to --smoke-test foreign target $target on host $host" >&2
        exit 2
    fi
    # Native Linux musl builds need musl-gcc for C crates (libgit2, sqlite, tree-sitter).
    if [[ "$target" == *-unknown-linux-musl ]]; then
        arch="${target%%-*}"
        cc_var="CC_${target//-/_}"
        if [[ "$host" == "$arch"-unknown-linux-* && -z "${!cc_var:-}" ]] && command -v musl-gcc >/dev/null 2>&1; then
            export "$cc_var=musl-gcc"
        fi
    fi
    cargo build --release --locked -p remote_server --target-dir "$target_dir" --target "$target"
    if [[ "$smoke_test" == true ]]; then
        reported_version="$("$target_dir/$target/release/$binary" version | tr -d '\r\n')"
        if [[ -z "$reported_version" ]]; then
            echo "Smoke test failed: $binary version produced empty output" >&2
            exit 1
        fi
        if [[ -n "$expected_server_version" && "$reported_version" != "$expected_server_version" ]]; then
            echo "Smoke test failed: server reported version '$reported_version', expected '$expected_server_version'" >&2
            exit 1
        fi
    fi
    report "$target" "$binary"
    exit 0
fi

case "$host" in
    *-windows-*) host_binary="$binary_name.exe" ;;
    *) host_binary="$binary_name" ;;
esac
cargo build --release --locked -p remote_server --target-dir "$target_dir" --target "$host"
version="$("$target_dir/$host/release/$host_binary" version | tr -d '\r\n')"
reported_version="$version"
report "$host" "$host_binary"
for target in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
    [[ "$target" != "$host" ]] || continue
    rust_libdir="$(rustc --print target-libdir --target "$target" | tr -d '\r')"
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
            cc_var="CC_${target//-/_}"
            if [[ -z "${!cc_var:-}" ]]; then
                export "$cc_var=musl-gcc"
            fi
        fi
        build=build
    fi

    cargo "$build" --release --locked -p remote_server --target-dir "$target_dir" --target "$target"
    reported_version=""
    report "$target" "$binary_name"
done

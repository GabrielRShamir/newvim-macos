#!/usr/bin/env python3
"""Assemble and verify cross-platform newvim-remote-server archive sets."""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tarfile
import zipfile

REQUIRED_PLATFORMS = frozenset(
    {
        ("macos", "x86_64"),
        ("macos", "aarch64"),
        ("linux", "x86_64"),
        ("linux", "aarch64"),
        ("windows", "x86_64"),
        ("windows", "aarch64"),
    }
)

MANIFEST_FILENAME = "manifest.json"
CHECKSUMS_FILENAME = "SHA256SUMS"


def expected_archive_name(os_name: str, arch: str) -> str:
    ext = "zip" if os_name == "windows" else "gz"
    return f"newvim-remote-server-{os_name}-{arch}.{ext}"


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def verify_archive_payload(path: Path, os_name: str) -> int:
    """Verify archive format and return uncompressed byte count."""
    if os_name == "windows":
        if path.suffix != ".zip":
            raise ValueError(f"{path.name}: Windows archive must end with .zip")
        with zipfile.ZipFile(path, "r") as archive:
            bad_member = archive.testzip()
            if bad_member is not None:
                raise ValueError(f"{path.name}: corrupt ZIP member {bad_member}")
            names = archive.namelist()
            if names != ["remote_server.exe"]:
                raise ValueError(
                    f"{path.name}: Windows ZIP must contain exactly ['remote_server.exe'], got {names}"
                )
            info = archive.getinfo("remote_server.exe")
            if info.file_size == 0:
                raise ValueError(f"{path.name}: remote_server.exe is empty")
            return info.file_size

    if path.suffix != ".gz":
        raise ValueError(f"{path.name}: {os_name} archive must end with .gz")
    total = 0
    with gzip.open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            total += len(chunk)
    if total == 0:
        raise ValueError(f"{path.name}: decompressed payload is empty")
    return total


def find_meta_files(input_dirs: list[Path]) -> list[Path]:
    found: list[Path] = []
    for root in input_dirs:
        if not root.exists():
            raise ValueError(f"Input directory does not exist: {root}")
        for path in sorted(root.rglob("*.meta.json")):
            if path.is_file():
                found.append(path)
    return found


def assemble(args: argparse.Namespace) -> int:
    input_dirs = [Path(d) for d in args.input_dir]
    meta_files = find_meta_files(input_dirs)
    if not meta_files:
        raise ValueError("No *.meta.json files found in input directories")

    entries: dict[tuple[str, str], tuple[dict, Path]] = {}
    pinned_commit: str | None = args.expected_commit or None
    pinned_channel: str | None = args.expected_channel or None
    pinned_server_version: str | None = args.expected_server_version or None
    pinned_app_version: str | None = None

    for meta_path in meta_files:
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
        if meta.get("schema_version") != 1:
            raise ValueError(f"{meta_path}: unsupported schema_version {meta.get('schema_version')!r}")

        os_name = meta.get("os", "")
        arch = meta.get("arch", "")
        platform = (os_name, arch)
        if platform not in REQUIRED_PLATFORMS:
            raise ValueError(f"{meta_path}: unsupported platform {platform!r}")
        if platform in entries:
            prev_target = entries[platform][0].get("target")
            raise ValueError(
                f"Duplicate platform {os_name}-{arch}: {prev_target} and {meta.get('target')} "
                "(pick one Linux ABI per distribution)"
            )

        filename = meta.get("filename", "")
        expected_name = expected_archive_name(os_name, arch)
        if filename != expected_name:
            raise ValueError(f"{meta_path}: filename {filename!r} != expected {expected_name!r}")

        if args.require_smoke_test and not meta.get("smoke_tested", False):
            raise ValueError(f"{meta_path}: target {meta.get('target')} was not smoke-tested")

        server_version = meta.get("server_version", "")
        if not server_version:
            raise ValueError(f"{meta_path}: missing server_version")
        channel = meta.get("channel", "")
        if not channel:
            raise ValueError(f"{meta_path}: missing channel")
        commit = meta.get("commit", "")
        app_version = meta.get("app_version", "")

        if pinned_server_version is None:
            pinned_server_version = server_version
        elif server_version != pinned_server_version:
            raise ValueError(
                f"{meta_path}: server_version mismatch ({server_version!r} != {pinned_server_version!r})"
            )

        if pinned_channel is None:
            pinned_channel = channel
        elif channel != pinned_channel:
            raise ValueError(f"{meta_path}: channel mismatch ({channel!r} != {pinned_channel!r})")

        if pinned_commit is None:
            pinned_commit = commit
        elif commit != pinned_commit:
            raise ValueError(f"{meta_path}: commit mismatch ({commit!r} != {pinned_commit!r})")

        if pinned_app_version is None:
            pinned_app_version = app_version
        elif app_version != pinned_app_version:
            raise ValueError(
                f"{meta_path}: app_version mismatch ({app_version!r} != {pinned_app_version!r})"
            )

        archive_path = meta_path.parent / filename
        if not archive_path.is_file():
            # Fallback: look for the archive anywhere in the same input roots.
            candidates = [
                candidate
                for root in input_dirs
                for candidate in root.rglob(filename)
                if candidate.is_file()
            ]
            if len(candidates) != 1:
                raise ValueError(f"{meta_path}: archive {filename} not found next to metadata")
            archive_path = candidates[0]

        actual_size = archive_path.stat().st_size
        if actual_size != meta.get("size_bytes"):
            raise ValueError(
                f"{archive_path}: size {actual_size} != metadata size_bytes {meta.get('size_bytes')}"
            )
        actual_sha = sha256_file(archive_path)
        if actual_sha != meta.get("sha256"):
            raise ValueError(
                f"{archive_path}: sha256 {actual_sha} != metadata sha256 {meta.get('sha256')}"
            )
        verify_archive_payload(archive_path, os_name)
        entries[platform] = (meta, archive_path)

    if not args.allow_partial:
        missing = sorted(REQUIRED_PLATFORMS - set(entries.keys()))
        if missing:
            missing_names = ", ".join(f"{o}-{a}" for o, a in missing)
            raise ValueError(f"Missing required server platforms: {missing_names}")

    output_dir = Path(args.output_dir)
    if output_dir.exists():
        shutil.rmtree(output_dir)
    output_dir.mkdir(parents=True, exist_ok=True)

    manifest_archives: dict[str, dict] = {}
    checksum_lines: list[str] = []

    for platform in sorted(entries.keys()):
        meta, src_path = entries[platform]
        os_name, arch = platform
        key = f"{os_name}-{arch}"
        dst_path = output_dir / meta["filename"]
        shutil.copy2(src_path, dst_path)
        manifest_archives[key] = {
            "filename": meta["filename"],
            "os": os_name,
            "arch": arch,
            "target": meta["target"],
            "sha256": meta["sha256"],
            "size_bytes": meta["size_bytes"],
            "smoke_tested": bool(meta.get("smoke_tested", False)),
        }
        checksum_lines.append(f"{meta['sha256']}  {meta['filename']}")

    manifest = {
        "schema_version": 1,
        "channel": pinned_channel,
        "app_version": pinned_app_version or "",
        "commit": pinned_commit or "",
        "server_version": pinned_server_version,
        "archives": manifest_archives,
    }
    manifest_path = output_dir / MANIFEST_FILENAME
    manifest_path.write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")

    checksums_path = output_dir / CHECKSUMS_FILENAME
    checksums_path.write_text("\n".join(checksum_lines) + "\n", encoding="utf-8")

    if args.pack_tar_gz:
        pack_path = Path(args.pack_tar_gz)
        pack_path.parent.mkdir(parents=True, exist_ok=True)
        with pack_path.open("wb") as raw:
            with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as gz:
                with tarfile.open(fileobj=gz, mode="w") as tar:
                    for item in sorted(output_dir.iterdir()):
                        info = tar.gettarinfo(str(item), arcname=item.name)
                        info.uid = 0
                        info.gid = 0
                        info.uname = ""
                        info.gname = ""
                        info.mtime = 1577836800  # 2020-01-01T00:00:00Z
                        with item.open("rb") as handle:
                            tar.addfile(info, handle)

    print(
        f"Assembled {len(manifest_archives)} server archive(s) for "
        f"{pinned_channel}/{pinned_server_version} in {output_dir}"
    )
    return 0


def verify(args: argparse.Namespace) -> int:
    directory = Path(args.dir)
    manifest_path = directory / MANIFEST_FILENAME
    if not manifest_path.is_file():
        raise ValueError(f"Missing {MANIFEST_FILENAME} in {directory}")

    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    if manifest.get("schema_version") != 1:
        raise ValueError(f"Unsupported manifest schema_version: {manifest.get('schema_version')!r}")

    if args.expected_commit and manifest.get("commit") != args.expected_commit:
        raise ValueError(
            f"Manifest commit {manifest.get('commit')!r} != expected {args.expected_commit!r}"
        )
    if args.expected_channel and manifest.get("channel") != args.expected_channel:
        raise ValueError(
            f"Manifest channel {manifest.get('channel')!r} != expected {args.expected_channel!r}"
        )
    if args.expected_server_version and manifest.get("server_version") != args.expected_server_version:
        raise ValueError(
            f"Manifest server_version {manifest.get('server_version')!r} != "
            f"expected {args.expected_server_version!r}"
        )

    archives = manifest.get("archives")
    if not isinstance(archives, dict) or not archives:
        raise ValueError("Manifest contains no archives")

    seen_platforms: set[tuple[str, str]] = set()
    listed_filenames: set[str] = set()

    for key, entry in sorted(archives.items()):
        os_name = entry.get("os", "")
        arch = entry.get("arch", "")
        if key != f"{os_name}-{arch}":
            raise ValueError(f"Manifest key {key!r} does not match os/arch {os_name}-{arch}")
        platform = (os_name, arch)
        if platform not in REQUIRED_PLATFORMS:
            raise ValueError(f"Manifest lists unsupported platform {platform!r}")
        filename = entry.get("filename", "")
        if filename != expected_archive_name(os_name, arch):
            raise ValueError(f"Manifest filename {filename!r} is invalid for {key}")

        archive_path = directory / filename
        if not archive_path.is_file():
            raise ValueError(f"Missing archive listed in manifest: {archive_path}")
        actual_size = archive_path.stat().st_size
        if actual_size != entry.get("size_bytes"):
            raise ValueError(
                f"{filename}: size {actual_size} != manifest size_bytes {entry.get('size_bytes')}"
            )
        actual_sha = sha256_file(archive_path)
        if actual_sha != entry.get("sha256"):
            raise ValueError(f"{filename}: sha256 mismatch ({actual_sha} != {entry.get('sha256')})")
        verify_archive_payload(archive_path, os_name)
        seen_platforms.add(platform)
        listed_filenames.add(filename)

    if args.require_all_six:
        missing = sorted(REQUIRED_PLATFORMS - seen_platforms)
        if missing:
            missing_names = ", ".join(f"{o}-{a}" for o, a in missing)
            raise ValueError(f"Manifest is missing required platforms: {missing_names}")

    # Refuse stray/stale server archives that are not accounted for in manifest.json.
    for item in sorted(directory.iterdir()):
        if item.name.startswith("newvim-remote-server-") and item.name not in listed_filenames:
            raise ValueError(f"Unexpected archive not listed in {MANIFEST_FILENAME}: {item.name}")

    print(
        f"Verified {len(listed_filenames)} server archive(s) in {directory} "
        f"({manifest.get('channel')}/{manifest.get('server_version')})"
    )
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)

    assemble_p = subparsers.add_parser("assemble", help="Assemble and verify built archives")
    assemble_p.add_argument("--input-dir", action="append", required=True)
    assemble_p.add_argument("--output-dir", required=True)
    assemble_p.add_argument("--expected-commit", default="")
    assemble_p.add_argument("--expected-channel", default="")
    assemble_p.add_argument("--expected-server-version", default="")
    assemble_p.add_argument("--require-smoke-test", action="store_true")
    assemble_p.add_argument("--allow-partial", action="store_true")
    assemble_p.add_argument("--pack-tar-gz", default="")
    assemble_p.set_defaults(func=assemble)

    verify_p = subparsers.add_parser("verify", help="Verify an assembled remote_servers directory")
    verify_p.add_argument("--dir", required=True)
    verify_p.add_argument("--expected-commit", default="")
    verify_p.add_argument("--expected-channel", default="")
    verify_p.add_argument("--expected-server-version", default="")
    verify_p.add_argument("--require-all-six", action="store_true")
    verify_p.set_defaults(func=verify)

    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return args.func(args)
    except (ValueError, OSError, json.JSONDecodeError, zipfile.BadZipFile) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())

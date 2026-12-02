#!/usr/bin/env python3
"""Copy more Zed crates into this repo.

Usage: scripts/vendor_zed.py <path-to-zed-checkout> <crate> [<crate>...]

Copies each named crate that is not here yet, and registers it in the root Cargo.toml
(member + workspace dependency line, taken from Zed's manifest). Crates already present
are never touched: vendored crates are edited in place, and re-syncing with upstream is
a git merge, not a re-copy. Dependencies are NOT followed automatically; cargo will name
whatever is missing, and most of what Zed crates pull in (client, telemetry, AI) is
deliberately absent here (docs/adr/0002).
"""
import json, re, shutil, subprocess, sys
from pathlib import Path

if len(sys.argv) < 3:
    sys.exit(__doc__)
zed = Path(sys.argv[1]).resolve()
dst = Path(__file__).resolve().parent.parent
wanted = sys.argv[2:]

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
    cwd=zed, stderr=subprocess.DEVNULL))
pkgs = {p["name"]: p for p in meta["packages"]}
upstream_manifest = (zed / "Cargo.toml").read_text()
root = (dst / "Cargo.toml").read_text()

for name in wanted:
    if name not in pkgs:
        sys.exit(f"{name}: no such crate in {zed}")
    rel = Path(pkgs[name]["manifest_path"]).parent.relative_to(zed).as_posix()
    if (dst / rel).exists():
        print(f"{name}: already vendored, left alone")
        continue
    shutil.copytree(zed / rel, dst / rel, ignore=shutil.ignore_patterns("target"))

    # Drop dev-dependencies on crates we do not have; their tests will not build anyway.
    here = {p.name for p in (dst / "crates").iterdir()}
    manifest = dst / rel / "Cargo.toml"
    section, out = "", []
    for line in manifest.read_text().splitlines():
        if line.startswith("["):
            section = line
        m = re.match(r"^([A-Za-z0-9_-]+)(\.workspace)?\s*=", line)
        if "dev-dependencies" in section and m and m.group(1) in pkgs and m.group(1) not in here:
            continue
        out.append(line)
    manifest.write_text("\n".join(out) + "\n")

    members = re.search(r"(?s)^members = \[\n(.*?)^\]", root, flags=re.M)
    entries = sorted(set(members.group(1).splitlines()) | {f'    "{rel}",'})
    root = root[:members.start(1)] + "\n".join(entries) + "\n" + root[members.end(1):]
    dep = re.search(rf'(?m)^{re.escape(name)} = \{{ path = .*\n', upstream_manifest)
    if dep and dep.group(0) not in root:
        anchor = "\n#\n# External crates\n#\n"
        assert anchor in root, "root Cargo.toml lost its `External crates` heading"
        root = root.replace(anchor, dep.group(0) + anchor, 1)
    print(f"{name}: vendored to {rel}")

(dst / "Cargo.toml").write_text(root)

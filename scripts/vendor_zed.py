#!/usr/bin/env python3
"""Copy the minimal set of Zed crates needed for plain text editing into this repo.

Usage: scripts/vendor_zed.py <path-to-zed-checkout>

Re-runnable: wipes and re-copies every vendored crate, so local edits to vendored
crates are lost. Commit before re-syncing and re-apply with git.
"""
import json, re, shutil, subprocess, sys
from pathlib import Path

# Crates our app uses directly. Everything they depend on (normal + build deps) is pulled in.
ROOTS = [
    "editor", "workspace", "search", "go_to_line", "file_finder", "command_palette",
    "assets", "languages", "zlog_settings", "gpui_platform", "release_channel", "theme_settings",
]
# Root files/dirs copied verbatim (paths relative to the zed checkout).
EXTRA = [
    "assets", "rust-toolchain.toml", ".cargo/config.toml", "clippy.toml", "Cargo.lock",
    "LICENSE-GPL", "LICENSE-APACHE",
]
OWN_MEMBERS = ["crates/newvim", "crates/newvim_panes"]

zed = Path(sys.argv[1]).resolve()
dst = Path(__file__).resolve().parent.parent

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--no-deps", "--format-version", "1"], cwd=zed))
pkgs = {p["name"]: p for p in meta["packages"]}

seen, stack = set(), list(ROOTS)
while stack:
    n = stack.pop()
    if n in seen:
        continue
    seen.add(n)
    stack += [d["name"] for d in pkgs[n]["dependencies"]
              if d["name"] in pkgs and d["kind"] in (None, "build")]

rel = {n: Path(pkgs[n]["manifest_path"]).parent.relative_to(zed).as_posix() for n in seen}
dropped = set(pkgs) - seen

for n, r in sorted(rel.items()):
    shutil.rmtree(dst / r, ignore_errors=True)
    shutil.copytree(zed / r, dst / r, ignore=shutil.ignore_patterns("target"))
    # Strip dev-dependencies on crates we don't vendor (tests using them won't build).
    manifest = dst / r / "Cargo.toml"
    lines, section, out = manifest.read_text().splitlines(), "", []
    for line in lines:
        if line.startswith("["):
            section = line
        m = re.match(r"^([A-Za-z0-9_-]+)(\.workspace)?\s*=", line)
        if "dev-dependencies" in section and m and m.group(1) in dropped:
            continue
        out.append(line)
    manifest.write_text("\n".join(out) + "\n")

for e in EXTRA:
    s, d = zed / e, dst / e
    d.parent.mkdir(parents=True, exist_ok=True)
    if s.is_dir():
        shutil.copytree(s, d, dirs_exist_ok=True)
    else:
        shutil.copy2(s, d)

# Root Cargo.toml: only our members, and no workspace deps pointing at crates we dropped.
text = (zed / "Cargo.toml").read_text()
members = sorted(set(rel.values()) | set(OWN_MEMBERS))
text = re.sub(r"(?s)^members = \[.*?^\]", "members = [\n" +
              "".join(f'    "{m}",\n' for m in members) + "]", text, count=1, flags=re.M)
text = re.sub(r'(?m)^default-members = \[.*\]', 'default-members = ["crates/newvim"]', text)
text = re.sub(r'(?m)^([A-Za-z0-9_-]+) = \{ path = "(crates|tooling)/[^"]+".*\n',
              lambda m: "" if m.group(1) in dropped else m.group(0), text)
text = re.sub(r"(?m)^scratch = \{ path = .*\n", "", text)
text = re.sub(r"(?s)\n\[workspace\.metadata\.dylint\].*?(?=\n\[|\Z)", "\n", text)
text = text.replace("[workspace.dependencies]\n", "[workspace.dependencies]\nnewvim_panes = { path = \"crates/newvim_panes\" }\n", 1)
text = text.replace("[workspace.package]\n", "[workspace.metadata]\nname = \"newvim-workspace\"\n\n[workspace.package]\n", 1)
(dst / "Cargo.toml").write_text(text)

# Small source patches that make vendored crates stand alone without Zed's `zed` crate.
PATCHES = [
    ("crates/paths/src/paths.rs", 'pub const APP_NAME: &str = "Zed";', 'pub const APP_NAME: &str = "NewVim";'),
    ("crates/release_channel/src/lib.rs", '"../../zed/RELEASE_CHANNEL"', '"../../newvim/RELEASE_CHANNEL"'),
]
for path, old, new in PATCHES:
    f = dst / path
    s = f.read_text()
    assert old in s or new in s, f"patch target moved upstream: {path}: {old}"
    f.write_text(s.replace(old, new))
    subprocess.run(["rustfmt", "--edition", "2024", str(f)], check=True)

print(f"vendored {len(seen)} of {len(pkgs)} crates")

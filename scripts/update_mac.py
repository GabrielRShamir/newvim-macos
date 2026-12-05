#!/usr/bin/env python3
"""Keeps one installed NewVim.app current with origin/main (decision D022).

  scripts/update_mac.py [update] [--branch main]   build, stage, verify, swap in
  scripts/update_mac.py install-cli                write ~/.local/bin/newvim

Env: NEWVIM_APP (default ~/Applications/NewVim.app), NEWVIM_UPDATE_HOME (state and build
cache, default ~/.local/share/newvim-update), NEWVIM_UPDATE_REPO (default: this repo's origin).
The installed app changes only after a full build, signature and bundle-id check, and only
while NewVim is closed. Any failure leaves the installed app as it was. See docs/release/local-update.md.
"""
import argparse, fcntl, json, os, plistlib, re, shlex, shutil, subprocess, sys, time
from pathlib import Path

BUNDLE_ID = "dev.newvim.NewVim.prealpha"
CLI_MARK = "# newvim-update-cli"
HERE = Path(__file__).resolve().parent


def say(msg):
    print(f"newvim-update: {msg}", flush=True)


def run(*cmd, cwd=None):
    return subprocess.run(cmd, cwd=cwd, check=True, capture_output=True, text=True).stdout.strip()


def is_open(app):
    # shortcut: matches argv[0] under the bundle, so a renamed copy of the binary is missed.
    ps = subprocess.run(["ps", "-axo", "command="], check=True, capture_output=True, text=True).stdout
    prefixes = {str(app) + "/Contents/MacOS/", str(app.resolve()) + "/Contents/MacOS/"}
    return any(line.strip().startswith(tuple(prefixes)) for line in ps.splitlines())


def verify(app):
    """Raises unless the bundle has a valid signature, our bundle id and a runnable executable."""
    subprocess.run(["codesign", "--verify", "--strict", "--deep", str(app)], check=True, capture_output=True)
    info = plistlib.loads((app / "Contents/Info.plist").read_bytes())
    if info.get("CFBundleIdentifier") != BUNDLE_ID:
        raise RuntimeError(f"bundle id is {info.get('CFBundleIdentifier')!r}, want {BUNDLE_ID!r}")
    exe = app / "Contents/MacOS" / info.get("CFBundleExecutable", "")
    if not (exe.is_file() and os.access(exe, os.X_OK)):
        raise RuntimeError(f"missing executable {exe}")
    sig = subprocess.run(["codesign", "-dv", str(app)], capture_output=True, text=True).stderr
    if f"Identifier={BUNDLE_ID}" not in sig:
        raise RuntimeError("signature identifier does not match the bundle id")


def sync_source(src, repo, branch):
    if not (src / ".git").exists():
        src.mkdir(parents=True, exist_ok=True)
        run("git", "init", "-q", cwd=src)
        run("git", "remote", "add", "origin", repo, cwd=src)
    run("git", "remote", "set-url", "origin", repo, cwd=src)
    run("git", "fetch", "-q", "origin", f"+refs/heads/{branch}:refs/remotes/origin/{branch}", cwd=src)
    sha = run("git", "rev-parse", f"refs/remotes/origin/{branch}", cwd=src)
    run("git", "checkout", "-q", "--detach", "--force", sha, cwd=src)
    run("git", "clean", "-fdq", cwd=src)  # leaves ignored target/ (the build cache) alone
    return sha


def recover(app, new, old, record):
    """Undo a swap that a crash left half done; drop stale staging."""
    if old.exists():
        if app.exists():
            try:
                verify(app)
            except (subprocess.CalledProcessError, RuntimeError, OSError):
                shutil.rmtree(new, ignore_errors=True)
                os.rename(app, new)
        if not app.exists():
            os.rename(old, app)
            record.unlink(missing_ok=True)
            say("restored the previous app from an interrupted update")
    for p in (new, old):
        shutil.rmtree(p, ignore_errors=True)


def read_record(path):
    try:
        return json.loads(path.read_text())
    except (OSError, ValueError):
        return {}


def write_record(path, sha, branch):
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps({"commit": sha, "branch": branch, "installed_at": int(time.time())}))
    os.replace(tmp, path)


def update(branch):
    app = Path(os.environ.get("NEWVIM_APP", "~/Applications/NewVim.app")).expanduser()
    home = Path(os.environ.get("NEWVIM_UPDATE_HOME", "~/.local/share/newvim-update")).expanduser()
    repo = os.environ.get("NEWVIM_UPDATE_REPO") or run("git", "remote", "get-url", "origin", cwd=HERE)
    new, old = (app.with_name(f".{app.name}.{s}") for s in ("new", "old"))
    record = home / "installed.json"
    home.mkdir(parents=True, exist_ok=True)
    lock = open(home / "lock", "w")
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        say("another update is running")
        return 0

    backup_disposable = False
    try:
        if old.exists() and is_open(app):
            say("deferred: NewVim is open, recovery will retry after it closes")
            return 0
        recover(app, new, old, record)
        src = home / "src"
        sha = sync_source(src, repo, branch)
        if read_record(record).get("commit") == sha and app.exists():
            verify(app)
            say(f"up to date at {sha[:12]}")
            return 0
        if is_open(app):
            say("deferred: NewVim is open, will retry on a later run")
            return 0

        subprocess.run([str(src / "scripts/bundle_mac.sh")], cwd=src, check=True)
        built = src / "target/release/bundle/NewVim.app"
        run("ditto", str(built), str(new))
        run("codesign", "--force", "--deep", "--sign", "-", str(new))
        verify(new)

        if is_open(app):  # it may have been launched during the build
            say("deferred: NewVim was opened during the build")
            return 0
        moved = installed = False
        try:
            if app.exists():
                os.rename(app, old)
                moved = True
            os.rename(new, app)
            installed = True
            verify(app)
            write_record(record, sha, branch)
            backup_disposable = True
        except BaseException:
            if installed:
                os.rename(app, new)
            if moved:
                os.rename(old, app)
                backup_disposable = True
            raise
        say(f"updated to {sha[:12]}")
        return 0
    except (subprocess.CalledProcessError, RuntimeError, OSError) as e:
        detail = (getattr(e, "stderr", None) or "").strip()
        say(f"failed, installed app left unchanged: {e} {detail}".strip())
        return 1
    finally:
        shutil.rmtree(new, ignore_errors=True)
        if backup_disposable:
            shutil.rmtree(old, ignore_errors=True)


def install_cli():
    app = Path(os.environ.get("NEWVIM_APP", "~/Applications/NewVim.app")).expanduser()
    dest = Path(os.environ.get("NEWVIM_CLI", "~/.local/bin/newvim")).expanduser()
    if dest.exists() and CLI_MARK not in dest.read_text(errors="ignore"):
        say(f"{dest} exists and is not ours; not overwriting")
        return 1
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_text(f'#!/bin/sh\n{CLI_MARK}: forwards to the installed app\n'
                    f'exec {shlex.quote(str(app / "Contents/MacOS/newvim"))} "$@"\n')
    dest.chmod(0o755)
    say(f"installed {dest}")
    return 0


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("command", nargs="?", choices=["update", "install-cli"], default="update")
    ap.add_argument("--branch", default="main", help="opt in to a feature branch for testing")
    args = ap.parse_args()
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._/-]*", args.branch):
        ap.error("bad branch name")
    return install_cli() if args.command == "install-cli" else update(args.branch)


if __name__ == "__main__":
    sys.exit(main())

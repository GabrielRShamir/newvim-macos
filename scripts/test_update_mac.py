#!/usr/bin/env python3
"""Regression tests for update_mac.py. Run: python3 scripts/test_update_mac.py

Uses a fake local git remote whose bundle_mac.sh makes a tiny real bundle (no cargo), real
codesign, and a PATH shim to force signing / verification failures. Never touches ~/Applications.
"""
import hashlib, os, signal, subprocess, tempfile, unittest
from pathlib import Path

UPDATER = Path(__file__).resolve().parent / "update_mac.py"

FAKE_BUNDLE = r"""#!/bin/bash
set -e
echo build >> "$NEWVIM_TEST_LOG"
[ -z "${NEWVIM_TEST_FAIL_BUILD:-}" ] || { echo "forced build failure" >&2; exit 1; }
app=target/release/bundle/NewVim.app
rm -rf "$app"; mkdir -p "$app/Contents/MacOS"
cat > "$app/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>${NEWVIM_TEST_BUNDLE_ID:-dev.newvim.NewVim.prealpha}</string>
<key>CFBundleExecutable</key><string>newvim</string>
</dict></plist>
EOF
printf '#!/bin/sh\necho "newvim %s $*"\n' "$(cat VERSION)" > "$app/Contents/MacOS/newvim"
chmod +x "$app/Contents/MacOS/newvim"
"""

# codesign shim: SHIM_FAIL_SIGN=1 fails signing; SHIM_FAIL_PATH fails any call on that path.
SHIM = """#!/bin/sh
case " $* " in *" --sign "*) [ -z "$SHIM_FAIL_SIGN" ] || exit 1;; esac
for a in "$@"; do [ "$a" != "$SHIM_FAIL_PATH" ] || exit 1; done
exec /usr/bin/codesign "$@"
"""


def tree_hash(path):
    h = hashlib.sha256()
    for p in sorted(Path(path).rglob("*")):
        h.update(str(p.relative_to(path)).encode())
        if p.is_symlink():
            h.update(os.readlink(p).encode())
        elif p.is_file():
            h.update(p.read_bytes() + oct(p.stat().st_mode).encode())
    return h.hexdigest()


class UpdaterTest(unittest.TestCase):
    def setUp(self):
        self._tmp = tempfile.TemporaryDirectory()
        t = self.tmp = Path(self._tmp.name).resolve()
        self.remote, self.app, self.home = t / "remote", t / "Apps/NewVim.app", t / "state"
        (t / "Apps").mkdir()
        (t / "shim").mkdir()
        (t / "shim/codesign").write_text(SHIM)
        (t / "shim/codesign").chmod(0o755)
        (t / "shim/ps").write_text('#!/bin/sh\n[ -z "$SHIM_FAIL_PS" ] || exit 1\nexec /bin/ps "$@"\n')
        (t / "shim/ps").chmod(0o755)
        self.env = {**os.environ, "NEWVIM_APP": str(self.app), "NEWVIM_UPDATE_HOME": str(self.home),
                    "NEWVIM_UPDATE_REPO": str(self.remote), "NEWVIM_TEST_LOG": str(t / "builds"),
                    "NEWVIM_CLI": str(t / "bin/newvim"), "PATH": f"{t / 'shim'}:{os.environ['PATH']}"}
        self.git("init", "-q", "-b", "main", ".", cwd=self.remote)
        (self.remote / "scripts").mkdir()
        (self.remote / "scripts/bundle_mac.sh").write_text(FAKE_BUNDLE)
        (self.remote / "scripts/bundle_mac.sh").chmod(0o755)
        self.sha1 = self.commit("v1")

    def tearDown(self):
        self._tmp.cleanup()

    def git(self, *args, cwd=None):
        Path(cwd or self.remote).mkdir(exist_ok=True)
        return subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=cwd or self.remote,
                              check=True, capture_output=True, text=True).stdout.strip()

    def commit(self, version):
        (self.remote / "VERSION").write_text(version)
        self.git("add", "-A")
        self.git("commit", "-qm", version)
        return self.git("rev-parse", "HEAD")

    def update(self, **extra):
        r = subprocess.run(["python3", str(UPDATER)], env={**self.env, **extra}, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr

    def builds(self):
        p = self.tmp / "builds"
        return len(p.read_text().split()) if p.exists() else 0

    def recorded(self):
        import json
        return json.loads((self.home / "installed.json").read_text())["commit"]

    def run_app(self, *args):
        return subprocess.run([str(self.app / "Contents/MacOS/newvim"), *args], capture_output=True, text=True).stdout.strip()

    def no_leftovers(self):
        self.assertEqual(sorted(p.name for p in self.app.parent.iterdir()), ["NewVim.app"])

    def install_v1(self):
        rc, out = self.update()
        self.assertEqual(rc, 0, out)
        self.assertEqual(self.run_app("x"), "newvim v1 x")

    def test_refresh_then_skip(self):
        self.install_v1()
        self.assertEqual(self.recorded(), self.sha1)
        self.assertEqual(self.builds(), 1)
        rc, out = self.update()  # same commit: no rebuild
        self.assertEqual((rc, self.builds()), (0, 1), out)
        self.assertIn("up to date", out)
        sha2 = self.commit("v2")
        rc, out = self.update()
        self.assertEqual((rc, self.builds(), self.recorded()), (0, 2, sha2), out)
        self.assertEqual(self.run_app(), "newvim v2")
        self.no_leftovers()

    def test_build_failure_leaves_app_unchanged(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        rc, out = self.update(NEWVIM_TEST_FAIL_BUILD="1")
        self.assertEqual(rc, 1, out)
        self.assertEqual((tree_hash(self.app), self.recorded()), (before, self.sha1))
        self.assertEqual(self.run_app(), "newvim v1")
        self.no_leftovers()

    def test_sign_failure_leaves_app_unchanged(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        rc, out = self.update(SHIM_FAIL_SIGN="1")
        self.assertEqual(rc, 1, out)
        self.assertEqual((tree_hash(self.app), self.recorded()), (before, self.sha1))
        self.no_leftovers()

    def test_wrong_bundle_id_is_rejected(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        rc, out = self.update(NEWVIM_TEST_BUNDLE_ID="com.example.other")
        self.assertEqual(rc, 1, out)
        self.assertIn("bundle id", out)
        self.assertEqual(tree_hash(self.app), before)
        self.no_leftovers()

    def test_post_swap_failure_rolls_back(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        rc, out = self.update(SHIM_FAIL_PATH=str(self.app))  # verifying the installed path fails
        self.assertEqual(rc, 1, out)
        self.assertEqual((tree_hash(self.app), self.recorded()), (before, self.sha1))
        self.assertEqual(self.run_app(), "newvim v1")
        self.no_leftovers()

    def test_rollback_does_not_delete_the_installed_directory(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        bootstrap = f'''import os, runpy, shutil
remove = shutil.rmtree
def guarded(path, *args, **kwargs):
    if str(path) == os.environ["NEWVIM_APP"]:
        raise PermissionError("installed app cannot be recursively deleted")
    return remove(path, *args, **kwargs)
shutil.rmtree = guarded
runpy.run_path({str(UPDATER)!r}, run_name="__main__")
'''
        r = subprocess.run(["python3", "-c", bootstrap],
                           env={**self.env, "SHIM_FAIL_PATH": str(self.app)}, capture_output=True, text=True)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertEqual((tree_hash(self.app), self.recorded()), (before, self.sha1))
        self.assertEqual(self.run_app(), "newvim v1")
        self.no_leftovers()

    def test_failed_process_check_keeps_installed_app(self):
        self.install_v1()
        before = tree_hash(self.app)
        self.commit("v2")
        rc, out = self.update(SHIM_FAIL_PS="1")
        self.assertEqual(rc, 1, out)
        self.assertEqual((tree_hash(self.app), self.recorded()), (before, self.sha1))
        self.assertEqual(self.builds(), 1)
        self.no_leftovers()

    def test_deferred_while_open_then_installs(self):
        self.install_v1()
        before = tree_hash(self.app)
        sha2 = self.commit("v2")
        exe = str(self.app / "Contents/MacOS/newvim")
        open_app = subprocess.Popen(["bash", "-c", f'exec -a "{exe}" sleep 60'])
        try:
            rc, out = self.update()
            self.assertEqual((rc, self.builds(), tree_hash(self.app)), (0, 1, before), out)
            self.assertIn("deferred", out)
            self.assertEqual(self.recorded(), self.sha1)
        finally:
            open_app.send_signal(signal.SIGKILL)
            open_app.wait()
        rc, out = self.update()
        self.assertEqual((rc, self.recorded()), (0, sha2), out)
        self.assertEqual(self.run_app(), "newvim v2")
        self.no_leftovers()

    def test_interrupted_swap_is_restored(self):
        self.install_v1()
        os.rename(self.app, self.app.with_name(".NewVim.app.old"))  # crash between the two renames
        (self.app.parent / ".NewVim.app.new").mkdir()
        before = tree_hash(self.app.with_name(".NewVim.app.old"))
        os.remove(self.home / "installed.json")  # force the run past the skip check... then fail the build
        rc, out = self.update(NEWVIM_TEST_FAIL_BUILD="1")
        self.assertEqual(rc, 1, out)
        self.assertEqual(tree_hash(self.app), before)
        self.no_leftovers()

    def test_invalid_interrupted_candidate_keeps_good_backup(self):
        self.install_v1()
        before = tree_hash(self.app)
        os.rename(self.app, self.app.with_name(".NewVim.app.old"))
        self.app.mkdir()
        (self.app / "partial-candidate").write_text("invalid")
        self.commit("v2")
        rc, out = self.update(NEWVIM_TEST_FAIL_BUILD="1")
        self.assertEqual(rc, 1, out)
        self.assertEqual(tree_hash(self.app), before)
        self.assertEqual(self.run_app(), "newvim v1")
        self.no_leftovers()

    def test_cli_forwards_args_and_keeps_foreign_files(self):
        self.install_v1()
        rc, out = self.cli()
        self.assertEqual(rc, 0, out)
        cli = self.tmp / "bin/newvim"
        r = subprocess.run([str(cli), "a b", "c"], capture_output=True, text=True)
        self.assertEqual(r.stdout.strip(), "newvim v1 a b c")
        cli.write_text("#!/bin/sh\necho mine\n")
        rc, out = self.cli()
        self.assertEqual(rc, 1, out)
        self.assertEqual(cli.read_text(), "#!/bin/sh\necho mine\n")

    def cli(self):
        r = subprocess.run(["python3", str(UPDATER), "install-cli"], env=self.env, capture_output=True, text=True)
        return r.returncode, r.stdout + r.stderr


if __name__ == "__main__":
    unittest.main()

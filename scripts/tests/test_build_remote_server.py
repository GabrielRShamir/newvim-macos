"""Exercise archive contracts with a fake compiler; no cross toolchains required."""
import gzip
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
import zipfile


class RemoteServerBuildTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'scripts').mkdir()
        shutil.copy(Path(__file__).resolve().parents[1] / 'build_remote_server.sh',
                    self.root / 'scripts/build_remote_server.sh')
        (self.root / 'crates/newvim').mkdir(parents=True)
        (self.root / 'crates/newvim/RELEASE_CHANNEL').write_text('dev\n')
        self.bin = self.root / 'bin'
        self.bin.mkdir()
        self.stub('rustc', '#!/bin/sh\necho "host: aarch64-apple-darwin"\n')
        self.stub('cargo', '''#!/usr/bin/env python3
import os, pathlib, sys
args = sys.argv
root = pathlib.Path(args[args.index('--target-dir') + 1])
target = args[args.index('--target') + 1]
with (root.parent.parent / 'calls').open('a') as calls:
    calls.write(target + '\\n')
if os.environ.get('FAIL_BUILD'):
    sys.exit(17)
output = root / target / 'release'
output.mkdir(parents=True, exist_ok=True)
name = 'newvim-remote-server' + ('.exe' if 'windows' in target else '')
# Deliberately not executable: cross builds must never run their output.
(output / name).write_bytes(b'server bytes')
if os.environ.get('NATIVE_STUB'):
    (output / name).write_text('#!/bin/sh\\necho test-version\\n')
    (output / name).chmod(0o755)
''')
        self.env = dict(os.environ, PATH=str(self.bin) + os.pathsep + os.environ['PATH'])

    def stub(self, name, text):
        path = self.bin / name
        path.write_text(text)
        path.chmod(0o755)

    def run_build(self, *args):
        return subprocess.run(['bash', str(self.root / 'scripts/build_remote_server.sh'), *args],
                              env=self.env, capture_output=True, text=True)

    def test_all_six_platform_archives(self):
        for os_name, triple, extension in [
            ('macos', 'apple-darwin', 'gz'),
            ('linux', 'unknown-linux-musl', 'gz'),
            ('windows', 'pc-windows-msvc', 'zip'),
        ]:
            for arch in ['x86_64', 'aarch64']:
                target = f'{arch}-{triple}'
                with self.subTest(target=target):
                    result = self.run_build(target)
                    self.assertEqual(result.returncode, 0, result.stderr)
                    path = self.root / f'target/remote_server/dist/newvim-remote-server-{os_name}-{arch}.{extension}'
                    if extension == 'zip':
                        with zipfile.ZipFile(path) as archive:
                            self.assertEqual(archive.namelist(), ['remote_server.exe'])
                            self.assertEqual(archive.read('remote_server.exe'), b'server bytes')
                    else:
                        self.assertEqual(gzip.decompress(path.read_bytes()), b'server bytes')
        self.assertEqual(len((self.root / 'calls').read_text().splitlines()), 6)

    def test_default_build_keeps_versioned_binary(self):
        self.env['NATIVE_STUB'] = '1'
        result = self.run_build()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / 'calls').read_text(), 'aarch64-apple-darwin\n')
        output = self.root / 'target/remote_server/aarch64-apple-darwin'
        self.assertEqual((output / 'newvim-remote-server-dev-test-version').read_bytes(),
                         (output / 'release/newvim-remote-server').read_bytes())

    def test_build_failure_is_not_skipped(self):
        self.env['FAIL_BUILD'] = '1'
        self.assertEqual(self.run_build('aarch64-unknown-linux-musl').returncode, 17)
        self.assertFalse((self.root / 'target/remote_server/dist').exists())

    def test_bad_target_or_extra_arguments_do_not_build(self):
        for args in [('unsupported',), ('aarch64-apple-darwin', 'extra')]:
            self.assertEqual(self.run_build(*args).returncode, 2)
        self.assertFalse((self.root / 'calls').exists())


if __name__ == '__main__':
    unittest.main()

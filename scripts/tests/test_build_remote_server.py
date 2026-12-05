"""Exercise archive and server-pack contracts with a fake compiler; no cross toolchains required."""
import gzip
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
import zipfile

SCRIPTS_DIR = Path(__file__).resolve().parents[1]


class RemoteServerBuildTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / 'scripts').mkdir()
        shutil.copy(SCRIPTS_DIR / 'build_remote_server.sh',
                    self.root / 'scripts/build_remote_server.sh')
        (self.root / 'crates/newvim').mkdir(parents=True)
        (self.root / 'crates/newvim/RELEASE_CHANNEL').write_text('dev\n')
        (self.root / 'crates/newvim/Cargo.toml').write_text('[package]\nversion = "0.1.0"\n')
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
    version = os.environ.get('STUB_VERSION', 'test-version')
    (output / name).write_text(f'#!/bin/sh\\necho {version}\\n')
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

    def run_package(self, *args):
        return subprocess.run(['python3', str(SCRIPTS_DIR / 'package_remote_servers.py'), *args],
                              capture_output=True, text=True)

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
        for args in [
            ('unsupported',),
            ('aarch64-apple-darwin', 'extra'),
            ('--unknown', 'aarch64-apple-darwin'),
            ('--meta-out', str(self.root / 'meta.json')),
            ('--smoke-test',),
        ]:
            self.assertEqual(self.run_build(*args).returncode, 2, args)
        self.assertFalse((self.root / 'calls').exists())

    def test_smoke_test_checks_native_version_and_refuses_foreign_target(self):
        # Foreign target must be refused before cargo runs.
        foreign = self.run_build('--smoke-test', 'x86_64-unknown-linux-musl')
        self.assertEqual(foreign.returncode, 2)
        self.assertFalse((self.root / 'calls').exists())

        # Native mismatch fails clearly.
        self.env['NATIVE_STUB'] = '1'
        self.env['STUB_VERSION'] = 'deadbeef'
        self.env['EXPECTED_SERVER_VERSION'] = 'cafebabe'
        mismatch = self.run_build('--smoke-test', 'aarch64-apple-darwin')
        self.assertNotEqual(mismatch.returncode, 0)
        self.assertIn('cafebabe', mismatch.stderr)

        # Native match writes metadata with smoke_tested = True.
        self.env['STUB_VERSION'] = 'cafebabe'
        out_dir = self.root / 'staged'
        meta_path = out_dir / 'macos-aarch64.meta.json'
        ok = self.run_build(
            '--out-dir', str(out_dir),
            '--meta-out', str(meta_path),
            '--smoke-test',
            'aarch64-apple-darwin',
        )
        self.assertEqual(ok.returncode, 0, ok.stderr)
        meta = json.loads(meta_path.read_text(encoding='utf-8'))
        self.assertTrue(meta['smoke_tested'])
        self.assertEqual(meta['server_version'], 'cafebabe')
        self.assertEqual(meta['filename'], 'newvim-remote-server-macos-aarch64.gz')

    def test_assemble_and_verify_six_platform_server_pack(self):
        staging = self.root / 'matrix-artifacts'
        self.env['EXPECTED_SERVER_VERSION'] = '1111222233334444555566667777888899990000'
        targets = [
            'x86_64-apple-darwin',
            'aarch64-apple-darwin',
            'x86_64-unknown-linux-musl',
            'aarch64-unknown-linux-musl',
            'x86_64-pc-windows-msvc',
            'aarch64-pc-windows-msvc',
        ]
        for target in targets:
            per_target = staging / target
            res = self.run_build(
                '--out-dir', str(per_target),
                '--meta-out', str(per_target / f'{target}.meta.json'),
                target,
            )
            self.assertEqual(res.returncode, 0, res.stderr)

        assembled = self.root / 'assembled'
        pack_tar = self.root / 'newvim-remote-servers.tar.gz'
        res = self.run_package(
            'assemble',
            '--input-dir', str(staging),
            '--output-dir', str(assembled),
            '--expected-channel', 'dev',
            '--expected-server-version', '1111222233334444555566667777888899990000',
            '--pack-tar-gz', str(pack_tar),
        )
        self.assertEqual(res.returncode, 0, res.stderr)

        verify_res = self.run_package(
            'verify',
            '--dir', str(assembled),
            '--expected-channel', 'dev',
            '--expected-server-version', '1111222233334444555566667777888899990000',
            '--require-all-six',
        )
        self.assertEqual(verify_res.returncode, 0, verify_res.stderr)

        with tarfile.open(pack_tar, 'r:gz') as tar:
            names = sorted(tar.getnames())
        self.assertEqual(names, [
            'SHA256SUMS',
            'manifest.json',
            'newvim-remote-server-linux-aarch64.gz',
            'newvim-remote-server-linux-x86_64.gz',
            'newvim-remote-server-macos-aarch64.gz',
            'newvim-remote-server-macos-x86_64.gz',
            'newvim-remote-server-windows-aarch64.zip',
            'newvim-remote-server-windows-x86_64.zip',
        ])

        # Stray stale archive in assembled dir must fail verification.
        (assembled / 'newvim-remote-server-stale.gz').write_bytes(b'stale')
        stale_res = self.run_package('verify', '--dir', str(assembled), '--require-all-six')
        self.assertNotEqual(stale_res.returncode, 0)
        self.assertIn('Unexpected archive', stale_res.stderr)
        (assembled / 'newvim-remote-server-stale.gz').unlink()

        # Tampered archive of different size fails size check; same-size flip fails SHA-256 check.
        target_gz = assembled / 'newvim-remote-server-linux-x86_64.gz'
        original = target_gz.read_bytes()
        target_gz.write_bytes(gzip.compress(b'tampered'))
        size_res = self.run_package('verify', '--dir', str(assembled), '--require-all-six')
        self.assertNotEqual(size_res.returncode, 0)
        self.assertIn('size', size_res.stderr)

        flipped = bytearray(original)
        flipped[-1] ^= 0x01
        target_gz.write_bytes(bytes(flipped))
        tamper_res = self.run_package('verify', '--dir', str(assembled), '--require-all-six')
        self.assertNotEqual(tamper_res.returncode, 0)
        self.assertIn('sha256 mismatch', tamper_res.stderr)

    def test_assemble_rejects_missing_platform_duplicate_linux_abi_and_version_mismatch(self):
        staging = self.root / 'partial'
        self.env['EXPECTED_SERVER_VERSION'] = 'aaaa1111'
        res = self.run_build(
            '--out-dir', str(staging / 'a'),
            '--meta-out', str(staging / 'a/linux-x86_64.meta.json'),
            'x86_64-unknown-linux-musl',
        )
        self.assertEqual(res.returncode, 0, res.stderr)

        # Missing 5 platforms must fail without --allow-partial.
        missing = self.run_package(
            'assemble', '--input-dir', str(staging), '--output-dir', str(self.root / 'out1')
        )
        self.assertNotEqual(missing.returncode, 0)
        self.assertIn('Missing required server platforms', missing.stderr)

        # Duplicate Linux ABI (gnu + musl for x86_64) must fail.
        dup_staging = self.root / 'dup'
        shutil.copytree(staging, dup_staging)
        res_gnu = self.run_build(
            '--out-dir', str(dup_staging / 'b'),
            '--meta-out', str(dup_staging / 'b/linux-x86_64-gnu.meta.json'),
            'x86_64-unknown-linux-gnu',
        )
        self.assertEqual(res_gnu.returncode, 0, res_gnu.stderr)
        dup_res = self.run_package(
            'assemble', '--input-dir', str(dup_staging), '--output-dir', str(self.root / 'out2'),
            '--allow-partial',
        )
        self.assertNotEqual(dup_res.returncode, 0)
        self.assertIn('Duplicate platform linux-x86_64', dup_res.stderr)

        # Version mismatch across targets must fail.
        mismatch_staging = self.root / 'mismatch'
        shutil.copytree(staging, mismatch_staging)
        self.env['EXPECTED_SERVER_VERSION'] = 'bbbb2222'
        res_mac = self.run_build(
            '--out-dir', str(mismatch_staging / 'c'),
            '--meta-out', str(mismatch_staging / 'c/macos-aarch64.meta.json'),
            'aarch64-apple-darwin',
        )
        self.assertEqual(res_mac.returncode, 0, res_mac.stderr)
        mismatch_res = self.run_package(
            'assemble', '--input-dir', str(mismatch_staging), '--output-dir', str(self.root / 'out3'),
            '--allow-partial',
        )
        self.assertNotEqual(mismatch_res.returncode, 0)
        self.assertIn('server_version mismatch', mismatch_res.stderr)


if __name__ == '__main__':
    unittest.main()

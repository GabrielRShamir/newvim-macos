# Job 0053: remote server distribution

## Prepared, not shipped

- The single-target build entry point and archive formats are ready.
- Four Python tests pass, covering all six OS/architecture archive names, ZIP contents,
  gzip contents, native default behavior, failed builds and rejected targets/arguments.
- Bash syntax, ShellCheck and `git diff --check` pass.
- Tests use a fake compiler. No real server build or remote SSH session was run.
- CI runs the packaging tests on macOS. No release build matrix or publication exists yet.
- Job 0076 asks whether to bundle all six archives or publish a separate server pack.
  Do not resolve that policy without the accepted answer.

## Integration constraints

- `crates/newvim_tailnet/src/connect.rs` searches beside the executable, then the data
  directory's `remote_servers`. The app never downloads a server.
- `scripts/bundle_mac.sh` currently copies no server archives.
- `crates/remote/src/transport/ssh.rs` extracts Windows ZIP entry `remote_server.exe`.
  Keep that compatibility filename even though the built executable has a NewVim name.
- Dev client and server need the same source commit. Distribution must pin both to one
  revision and must not silently reuse an old archive from the fixed dist directory.
- Existing no-argument builds still build the native server, then optional Linux musl
  targets. Explicit target builds fail instead of silently skipping unavailable tools.
- Linux gnu and musl archives share a name; choose one ABI per distribution.
- Coordinate bundle edits with job 0055 (tsnet helper wiring).

## Suggested references checked

- https://github.com/EL4CTEO/fast-anything: targeted performance profiling/porting;
  no reason to rewrite this archive/distribution path.
- https://github.com/thesysdev/openui: generative UI; no UI is needed for archive creation.
- https://github.com/jmschrei/auto-optimize: measured optimization; defer tuning until real
  build sizes/times exist rather than add a dependency.
- REA inspected the installed Rex helper read-only at
  `/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex`.
  SHA-256: `da5c8d4e3fc4ffbe9c0443091fef9e31491ce49dd599da741f3f8d685aa9b2a9`.
  It is an arm64 Mach-O executable in a nested helper bundle; metadata requires macOS
  15.0. This proves local helper packaging only, not Rex's remote distribution behavior.
  Preserve NewVim's own minimum OS and upload design; copy no Rex implementation.
- GitHub runner labels were checked against
  https://docs.github.com/en/actions/reference/runners/github-hosted-runners:
  `macos-15-intel`, `macos-15`, `ubuntu-24.04`, `ubuntu-24.04-arm`,
  `windows-2025`, `windows-11-arm` are candidate native build hosts. Actual builds remain
  necessary to establish dependency support, minimum OS and available runner capacity.

## Remaining delivery

1. Apply the accepted answer to job 0076.
2. Build matching servers on each host, smoke-test `version`, verify archive payloads.
3. Wire selected distribution into app delivery; prove matching commit and missing/stale
   archive failures. Do not label packaging mocks as real platform build evidence.
4. Review the final changes, open a PR from `bb/0053`, then `bb report` with honest gaps.

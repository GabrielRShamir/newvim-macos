# Job 0053: remote server distribution

## Done and verified

- **Build and archive script (`scripts/build_remote_server.sh`):**
  - Supports `--out-dir DIR`, `--meta-out FILE`, and `--smoke-test` with an explicit Rust
    target, preventing reuse of stale archives from `target/remote_server/dist/`.
  - Strips `\r` from `rustc -vV` output and detects a working Python interpreter (`python3`
    or `python`) for Windows Git Bash compatibility.
  - Produces deterministic `.gz` archives on macOS/Linux and deterministic `.zip` archives
    containing `remote_server.exe` on Windows.
  - Exports `CC_<target>=musl-gcc` automatically on native Linux musl builds when
    `musl-gcc` is installed (matching Zed's Linux bundle script).
  - Never executes foreign binaries; `--smoke-test` runs `newvim-remote-server version`
    only on native builds and verifies it matches the expected `server_version`.
- **Six-target pack assembler and verifier (`scripts/package_remote_servers.py`):**
  - Enforces all six required platforms (`macos`, `linux`, `windows` x `x86_64`, `aarch64`),
    rejects missing platforms, duplicate Linux ABIs, mismatched commits/channels/versions,
    corrupted gzip/zip payloads, SHA-256 mismatches, and stray archives.
  - Writes `manifest.json`, `SHA256SUMS`, and an optional standalone `.tar.gz` server pack.
- **Native bundle lookup and manifest validation (`crates/newvim_tailnet/src/connect.rs`):**
  - Searches `Contents/Resources/remote_servers/` first inside a macOS `.app` bundle
    (keeping `Contents/MacOS/` strictly for Mach-O executables), then
    `<exe_dir>/remote_servers/`, `<exe_dir>/`, and `<data_dir>/remote_servers/`.
  - Validates `manifest.json` `server_version` against `remote::server_version` so stale
    packs are refused with a clear version error (or fall through to a matching pack);
    manual drop-in archives without a manifest continue to work.
  - Covered by 9 passing unit tests (`cargo test --locked -p newvim_tailnet`) and clean
    strict clippy (`cargo clippy --locked -p newvim_tailnet --all-targets -- -D warnings`).
- **Six-target GitHub Actions workflow (`.github/workflows/remote-server.yml`):**
  - Reusable (`workflow_call`) and manually dispatchable (`workflow_dispatch`) workflow
    building all six native host targets from one pinned commit (`macos-15`,
    `macos-15-intel`, `ubuntu-24.04`, `ubuntu-24.04-arm`, `windows-2025`,
    `windows-11-arm`), running `--smoke-test`, checking Linux musl linkage, and assembling
    both the verified directory artifact (Option A) and standalone `.tar.gz` server pack
    (Option B).
- **Opt-in macOS bundle staging (`scripts/bundle_mac.sh --remote-servers-dir DIR`):**
  - Verifies commit/channel/version/SHA-256 with `scripts/package_remote_servers.py verify`
    before copying into `NewVim.app/Contents/Resources/remote_servers/` and running strict
    ad-hoc code signing. Default `scripts/bundle_mac.sh` behavior stays unchanged until
    question 0076 is decided.
- **Real native macOS arm64 release build & verification:**
  - Built `aarch64-apple-darwin` with `scripts/build_remote_server.sh --smoke-test`:
    30 MB stripped binary, 14.6 MB `.gz` archive (14,625,988 bytes), `version` matched
    commit SHA, decompressed bytes matched binary byte-for-byte, `package_remote_servers.py`
    verified cleanly, and `codesign --verify --strict` passed on a test `.app` bundle with
    `Contents/Resources/remote_servers/`.
- **Packaging script tests (`scripts/tests/test_build_remote_server.py`):**
  - 7 passing tests covering all six platform archive names, ZIP/gzip payloads,
    `--smoke-test` match/mismatch/foreign refusal, six-platform assembly/tarball/verify,
    stale/tampered rejection, missing platform rejection, and duplicate Linux ABI rejection.
  - `bash -n`, `shellcheck`, Ruby YAML check, and `git diff --check` all pass.

## Integration constraints

- `crates/newvim_tailnet/src/connect.rs` never downloads a server over the network.
- `crates/remote/src/transport/ssh.rs` extracts Windows ZIP entry `remote_server.exe`.
  Keep that compatibility filename even though the built executable has a NewVim name.
- Dev/Nightly client and server must share one Git commit; Preview/Stable match package
  version. `manifest.json` enforces this before upload and during bundle staging.
- Coordinate any default `scripts/bundle_mac.sh` changes with job 0055 (tsnet helper wiring).

## Suggested references checked

- https://github.com/EL4CTEO/fast-anything: targeted performance profiling/porting;
  no reason to rewrite this archive/distribution path.
- https://github.com/thesysdev/openui: generative UI; no UI is needed for archive creation.
- https://github.com/jmschrei/auto-optimize: measured optimization; defer tuning until all
  six real build sizes/times exist rather than add a dependency.
- Inspected `/Applications/Rex.app/Contents/` read-only: keeps `Contents/MacOS/` clean for
  the main executable and places bundled resources in `Contents/Resources/` and helpers in
  `Contents/Helpers/`. NewVim adopts `Contents/Resources/remote_servers/` for server
  archives while preserving NewVim's own minimum OS (12.0) and offline SSH upload design.

## Remaining delivery (blocked on question 0076 / multi-OS runners)

1. Apply the accepted answer to question 0076 (Option A: bundle the verified
   `remote_servers` directory into release app builds by default; Option B: attach the
   standalone `.tar.gz` server pack to releases and document unpacking to
   `<data dir>/remote_servers`).
2. Run `.github/workflows/remote-server.yml` on GitHub Actions (after merge to `main` so
   `workflow_dispatch` is active) to prove real builds and `--smoke-test` on the other
   five host runners (`macos-15-intel`, `ubuntu-24.04`, `ubuntu-24.04-arm`,
   `windows-2025`, `windows-11-arm`).
3. Verify an end-to-end SSH remote session against a real peer with the packaged archive.

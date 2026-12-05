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

## Distribution: the Rex.app model (question 0076, decided 2026-12-04)

Learned from `/Applications/Rex.app` (REA plus `strings`): Rex bundles only its native
macOS server (`Contents/Helpers/Rex Server.rex`). For anything else, the app downloads a
signed server per release channel from its own release host, checks the signature, deletes
a download that fails the check, and falls back to the bundled server. NewVim does the same:

- `scripts/bundle_mac.sh --remote-servers-dir DIR` bundles only `manifest.json` plus the
  `newvim-remote-server-macos-*.gz` archives.
- When no bundled or cached archive matches, `crates/newvim_tailnet/src/server_release.rs`
  downloads `manifest.json`, `manifest.json.sig` and the platform archive from GitHub
  release `server-<server_version>` with `curl` (HTTPS only). It checks the signature with
  `ssh-keygen -Y verify` against `server_signers` (identity `newvim-release`, namespace
  `newvim-remote-server`), then the manifest's `server_version` and the archive's SHA-256,
  and caches the result in `<data dir>/remote_servers/<server_version>/`. A download that
  fails any check is deleted. The archive is still uploaded over ssh, so the remote host
  needs no internet access.
- `.github/workflows/remote-server.yml` with `publish: true` signs `manifest.json` using
  the `NEWVIM_SERVER_SIGNING_KEY` secret of the protected `server-release` environment
  (from `main` only), checks that signature against `server_signers`, and publishes the
  release through a draft. A release that already exists is never replaced.

## Remaining delivery

1. Create the GitHub environment `server-release` (required reviewer, deployment branch
   `main` only) and store the private signing key (`~/.ssh/newvim_server_signing` on the
   build Mac) there as the secret `NEWVIM_SERVER_SIGNING_KEY`.
2. Run `.github/workflows/remote-server.yml` with `publish: true` on GitHub Actions
   (after merge to `main`) to prove builds on the other five host runners and publish
   the first signed release.
3. Verify an end-to-end SSH remote session against a real peer, using both a bundled
   archive and a downloaded one.

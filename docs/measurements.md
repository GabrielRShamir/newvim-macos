# Measurements

How to measure: `cargo build --release -p newvim`, then
`scripts/measure.sh target/release/newvim --user-data-dir /tmp/newvim-measure`. The script
launches the app with an empty buffer, waits 10 s and reads memory. All numbers are macOS 27
(arm64, Apple M-series), Rust 1.100.0. Linux and Windows have not been measured.

Memory was read on 2026-12-02 for every row in one sitting: idle machine, screen unlocked,
display awake, the same throwaway profile, at least two runs per binary. RSS is the highest
run. Footprint is the usual run: about one run in eight reads 148 MB instead of 126 MB with
the same RSS. Under load or with the display asleep the footprint reads much lower (34 to
102 MB were seen while other builds ran); such runs are not in the tables.

The baseline and phase 1 binaries predate `--user-data-dir` (they would open that folder as a
project), so they were run with `HOME` set to an empty folder instead: the same empty
buffer and fresh profile. The current binary reads the same both ways (122.6 MB and 126 MB
with `HOME`, 121.7 MB and 126 MB with the flag).

## Per phase, old release profile

`lto = "thin"`, `debug = "limited"`, not stripped by the profile. "Packages" is the number
of distinct lines of `cargo tree -p newvim --prefix none -e normal`.

| Stage | Commit | Binary | Stripped | Idle RSS | Idle footprint | Packages | What changed the size |
|-------|--------|-------:|---------:|---------:|---------------:|---------:|-----------------------|
| Baseline (vendored Zed, 122 crates) | `bb43a77` | 124.8 MB | 90.7 MB | 125.3 MB | 124 MB | 766 | |
| Phase 1: no AI, telemetry, sign-in, collaboration | `8a289e9` | 105.8 MB | 77.0 MB | 121.2 MB | 123 MB | 691 | 75 packages and about 71,000 lines removed |
| Phase 2: configuration without Lua | `6b13596` | 133.2 MB | 98.3 MB | 130.5 MB | 126 MB | 927 | grammars (`syntax`), Vim/Helix, settings and key binding windows |
| Phase 3: extensions | `e4a0036` | 125.4 MB | 92.4 MB | 131.0 MB | 127 MB | 881 | WASM grammars made opt-in: wasmtime leaves the default build |
| Phase 4: Tailscale remote editing | `3027a5c` | 135.7 MB | 99.6 MB | 132.0 MB | 127 MB | 883 | the remote client (`remote`, terminal, SSH plumbing) |
| Phase 5: Org mode | `9e4a59d` | 137.0 MB | 100.6 MB | 131.9 MB | 127 MB | 886 | the Org grammar |

## Phases 6 and 7, tuned release profile

Commit `1c307b0` holds the size-tuned profile (phase 6) and the tabs module (phase 7); there
is no build of it with the old profile. The profile strips the binary, so both size columns
are the same.

| Build | Binary = stripped | Idle RSS | Idle footprint | Packages | Build time |
|-------|------------------:|---------:|---------------:|---------:|-----------:|
| Default, size-first: the profile as committed (`opt-level = "s"`, hot crates at 3) | 59.6 MB | 122.6 MB | 126 MB | 889 | 662 s |
| Default, speed-first: `--config 'profile.release.opt-level=3'` | 71.6 MB | 123.2 MB | 127 MB | 889 | 763 s |
| Core only: `--no-default-features` | 40.2 MB | 118.0 MB | 125 MB | 847 | 306 s |

Build times are rough: two other release builds ran on the same machine at the time, and
the core-only build ran last, after the default one. On the idle machine a full default
build takes 298 s.

`40950c7` (review fixes on top of `1c307b0`) was rebuilt and measured as a check: 59.6 MB
and 122.2 MB RSS, inside the budgets.

Size-first saves 12.0 MB (17 %) against speed-first, so it is the shipping profile. The
budgets that follow from these numbers are in ADR 0007.

Reading the two tables together: the stripped binary went from 90.7 MB to 59.6 MB (34 %
smaller) with seven phases of features added. Idle memory did not follow it: 125.3 MB RSS
at the baseline, 122.6 MB now. The old profile carried 130 to 132 MB from phase 2 on; the
tuned profile took about 10 MB of that back.

Other programs: `newvim-remote-server` (macOS arm64, old profile) is 76.1 MB; the optional
`newvim-tsnet` helper is 20.9 MB (darwin-arm64), 22.6 MB (linux-amd64), 22.8 MB
(windows-amd64). Neither is part of the editor binary.

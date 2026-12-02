# Measurements

How to measure: `cargo build --release -p newvim && scripts/measure.sh`. The script
launches the app with an empty buffer, waits 10 s, and reads memory. Numbers below are
macOS 27 (arm64, Apple M-series), Rust 1.100.0. Run twice; report the higher.

| Stage | Commit | Binary | Stripped | Idle RSS | Idle footprint | Notes |
|-------|--------|-------:|---------:|---------:|---------------:|-------|
| Baseline (vendored Zed, 122 crates) | `bb43a77` | 124.8 MB | 90.7 MB | 126.4 MB | 110 MB | `lto = "thin"`, `debug = "limited"`, 766 packages in `cargo tree` |
| Phase 1: no AI, telemetry, sign-in, collaboration | (this commit) | 105.8 MB | 77.0 MB | 120.9 MB | 98 MB | same profile, 691 packages |

Budgets are set in ADR 0007 once phase 1 and the release profile are in.

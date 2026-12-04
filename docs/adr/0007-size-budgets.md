# ADR 0007: Size and memory budgets

Status: accepted (2026-12-02). Phase 6 of the roadmap.

## Decision

NewVim stays small on every OS by three rules.

1. **One shipping profile, tuned for size.** `[profile.release]` in the root `Cargo.toml`:
   no debug info, symbols stripped, whole-program LTO (`lto = "fat"`, one codegen unit),
   `panic = "abort"`, and `opt-level = "s"` for everything except the crates on the
   typing, layout and painting path (`gpui` and its platform crates, `editor`,
   `multi_buffer`, `language`, `text`, `rope`, `sum_tree`, `tree-sitter`, `taffy`), which
   stay at `opt-level = 3`.
2. **A module pays for itself or stays out.** Every module is a Cargo feature
   (ADR 0001). Anything that adds more than 2 MB to the stripped binary is off by default
   until it is measured and argued for. Today that keeps `wasm-grammars` (wasmtime, about
   6.7 MB) out of the default build.
3. **Nothing runs until asked.** No helper process starts with the app. Language servers
   are off by default (`"enable_language_server": false`); when enabled, globally or for
   one language, a server starts the first time a file of its language is opened, and only
   if it is already installed: the app's HTTP client refuses every request, so nothing is
   ever downloaded. The Tailscale module runs the `tailscale` CLI only when its window is
   opened. The remote server is a separate program on the other machine.

## Budgets

Measured with `scripts/measure.sh` on macOS arm64 (see `docs/measurements.md`). A change
that crosses a budget needs a line in this ADR saying why.

| What | Measured (`1c307b0`) | Budget |
|------|---------------------:|-------:|
| Default build, stripped binary | 59.6 MB | 63 MB |
| Core-only build (`--no-default-features`), stripped binary | 40.2 MB | 42.5 MB |
| Idle RSS, default build | 122.6 MB | 129 MB |
| Idle footprint, default build | 126 MB | 133 MB |

Budgets are the measured value plus about 5 %. Idle memory barely follows the binary: the
binary went from 90.7 MB to 59.6 MB over the roadmap while idle RSS went from 125.3 MB to
122.6 MB. What is resident at idle is the UI framework, fonts, the window's graphics
surfaces and the loaded settings and themes, not module code, so the memory budgets guard
against regressions rather than promise further savings.

Linux and Windows have no numbers yet (no machine in this pass). The same profile applies
there; budgets for them are set when first measured, and until then the macOS budgets
are the reference.

## Why these choices

- `opt-level = "s"` with the typing and painting crates at 3: measured at `1c307b0`, the
  size-first binary is 59.6 MB and the speed-first one (`opt-level = 3` everywhere) is
  71.6 MB. That is 12.0 MB, 17 % of the speed-first binary, above the 10 % set as the
  line for keeping it. Idle memory is the same (121.7 against 123.2 MB RSS). Typing and
  scrolling speed were not compared side by side; the crates on that path stay at
  `opt-level = 3` so that there is nothing to compare.
- Fat LTO, one codegen unit, no debug info: with the old profile (`lto = "thin"`,
  `debug = "limited"`) the phase 5 binary was 100.6 MB stripped. A full release build
  takes about 5 minutes on this machine when it is idle (11 to 13 with two other builds
  running); the old profile was not timed on an idle machine, so no cost is claimed.

- `panic = "abort"`: a panic ends the process instead of unwinding. The app had no crash
  reporter to lose (it went with telemetry), and an unwound panic on the main thread ended
  the app anyway. The cost: a panic on a background thread now also ends the app, and
  unsaved edits are lost with it. If that proves too harsh, the alternative is to keep
  unwinding and pay its size.
- `strip = true`: backtraces from a release build have addresses, not names. Build with
  `--config 'profile.release.strip=false'` to investigate a crash.
- Language servers off by default is a product choice as much as a size one: a plain text
  editor should not start compilers in the background. It costs code intelligence out of
  the box; one setting turns it on.

## How to measure

```
cargo build --release -p newvim
scripts/measure.sh target/release/newvim --user-data-dir /tmp/newvim-measure
```

The script prints binary size, stripped size, and resident memory and footprint ten
seconds after launch with an empty buffer. Run it three times on an idle machine with the
screen unlocked, and record the highest RSS and the middle footprint in
`docs/measurements.md` after every phase or dependency change. About one run in eight
reports 22 MB more footprint with the same RSS, and a busy machine or a sleeping display
reports much less: neither is a change in the app.

## Out of scope

- Compressing the binary (UPX and the like): it trades size on disk for startup time and
  for trouble with code signing.
- `-Z build-std` and other nightly-only size work.
- Splitting grammars into loadable files. They are the largest single part of the
  `syntax` feature; revisit if the budget gets tight.

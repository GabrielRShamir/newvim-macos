<img src="assets/icon.svg" width="64" height="64" alt="">

# NewVim ~ MacOS

Created in [T3 Code](https://t3.codes).

A plain text editor built from [Zed](https://github.com/zed-industries/zed)'s editor crates, with no AI, collaboration, or telemetry wired in.

## Build & run

```sh
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer   # once; gpui needs Xcode, not just CLT
cargo run -- path/to/file.txt
```

## Layout

- `crates/newvim` — the app (`main.rs` wires up editor, workspace, find/replace, go-to-line, file finder, command palette).
- `crates/*` (everything else) — vendored Zed crates. Re-sync with `scripts/vendor_zed.py <zed-checkout>`; it re-applies the small patches listed in that script.

Vendored Zed code is GPL-3.0-or-later (see `LICENSE-GPL`).

<img width="1254" height="1254" alt="ChatGPT Image Dec 2, 2026, 01_57_39 PM-1" src="https://github.com/user-attachments/assets/c1df7c80-c001-48ef-abb5-535c97724aff" />

# NewVim ~ MacOS

Created in [T3 Code](https://t3.codes).

A macOS editor and workspace built from [Zed](https://github.com/zed-industries/zed)'s editor crates, with AI, telemetry, sign-in and collaboration removed, not just switched off. It is made of switchable modules; see `docs/adr/0001-modular-architecture.md`.

## Build & run

Select full Xcode before building.

```sh
scripts/bundle_mac.sh
open target/release/bundle/NewVim.app
```

For development, run `cargo run --locked -p newvim -- path/to/project`.
To open a file in the bundled app from a shell, use `open -a NewVim path/to/file`.

## Layout

- `crates/newvim` — the app (`main.rs` wires up editor, workspace, find/replace, go-to-line, file finder, command palette).
- `crates/newvim_*` — first-party modules and libraries (`newvim_panes`, `newvim_import`, `newvim_org`, `newvim_tabs`, `newvim_tailscale`).
- `crates/*` (everything else) — vendored Zed crates, edited in place. `scripts/vendor_zed.py` made the first copy; upstream re-syncs are now git merges.
- `docs/adr/` — one decision record per roadmap phase. `docs/measurements.md` — size and memory per phase.

Vendored Zed code is GPL-3.0-or-later (see `LICENSE-GPL`).

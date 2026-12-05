# Pre-alpha macOS bundle

A local test build of `NewVim.app`. It's ad-hoc signed and not notarized, has no auto-update and ships no DMG.

## Build

Needs full Xcode selected (`sudo xcode-select -s /Applications/Xcode.app/Contents/Developer`), not just the Command Line Tools.

```sh
scripts/bundle_mac.sh               # cargo build --release --locked -p newvim, then bundle
scripts/bundle_mac.sh --skip-build  # re-bundle the existing target/release/newvim
```

The app lands at `target/release/bundle/NewVim.app`. Open it with `open target/release/bundle/NewVim.app`, or copy it to `/Applications` and double-click it.

## What's in the bundle

- `Contents/MacOS/newvim`: the release binary. Themes, fonts, icons, default settings and keymaps are compiled in (`util::fs_embed!` embeds them in non-debug builds), so the app doesn't need a repo checkout and runs from any working directory.
- `Contents/Resources/Assets.car` + `AppIcon.icns`: compiled by `actool` from an Icon Composer `.icon` that the script generates from `docs/design/brand/app-icon-1024.png` (light, Cream) and `app-icon-dark-1024.png` (dark, Graphite). macOS 26+ reads `Assets.car` and switches with the system appearance. Older systems use the light `.icns`. If `actool` fails, the script falls back to `docs/design/brand/AppIcon.icns` (light only).
- `Info.plist`: name NewVim, bundle id `dev.newvim.NewVim.prealpha`, version from `crates/newvim/Cargo.toml`, `LSMinimumSystemVersion` 12.0 (matches `MACOSX_DEPLOYMENT_TARGET` in `.cargo/config.toml`).
- **Release channel:** `pre-alpha` (from `crates/newvim/RELEASE_CHANNEL`), matching the bundle and `scripts/build_remote_server.sh`. Pre-alpha builds intentionally keep using the existing `0-dev` workspace database (`<data dir>/db/0-dev/db.sqlite`, including under `--user-data-dir`) so saved workspaces from earlier `dev` builds stay available.
- Default dark theme is **NewVim Arcade**, set in `assets/settings/default.json` and in `assets/settings/initial_user_settings.json`, the template written to `~/.config/newvim/settings.json` on first launch. With `theme.mode` = `system`, a light-mode Mac still shows One Light.

## Known gaps

- **Gatekeeper.** The app is ad-hoc signed. A copy built on this Mac opens normally. A copy downloaded or AirDropped to another Mac is quarantined: right-click > Open, or run `xattr -dr com.apple.quarantine NewVim.app`.
- **No `newvim` CLI on PATH** or URL scheme. Finder lists NewVim as an alternate app for text, source, Markdown and image files.
- **Existing settings win.** If `~/.config/newvim/settings.json` already exists from a dev build, it still says `"dark": "One Dark"`. Change that line, or pick NewVim Arcade in the theme selector, to see Arcade.
- **No light Arcade theme.** Light mode uses One Light (design open question 3).
- Release builds use fat LTO with `codegen-units = 1` and take a long time (see `docs/measurements.md`). Use `--skip-build` to re-bundle.

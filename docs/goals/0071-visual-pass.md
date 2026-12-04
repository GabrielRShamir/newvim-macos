# Job 0071: NewVim visual pass

- Base: `origin/main` at `b7322aed4aa40375d19b7b3fd1866de2744ba6fa`.
- Built with `cargo build --locked -p newvim`; debug executable packaged with the existing bundle script. Test-only bundle ID: `dev.newvim.visual0071`.
- Separate disposable profiles under `/tmp/newvim-0071`; installed NewVim was not replaced.
- Default NewVim Arcade dark theme, per D036. Native macOS screenshots at 2x scale.

## Findings, most noticeable first

1. **Settings action clipped — fixed.** At the default 1252×918 pixel settings window, a long project name pushed “Edit in settings.json” outside the right edge. One `.flex_wrap()` on `render_files_header` lets the action occupy a second row. Existing labels, actions and keyboard focus remain intact. Clicked the recovered button and verified it opened the isolated profile's settings file.
2. **Terminal prompt symbols missing — follow-up 0073.** Several local shell prompt icons display as boxed question marks. Plain text is readable. Investigate font coverage/fallback before changing the font or terminal implementation.
3. **Quiet editor text too dim — follow-up 0073.** Theme token contrast against `#141217`: normal text 14.42:1, muted text 7.32:1, inactive line numbers 2.09:1, ordinary comments 3.63:1. Main labels read well; line numbers are noticeably harder to scan. Ratios are calculated from the theme tokens, not a claim of a complete accessibility audit.
4. **Full-screen shortcut needs investigation — follow-up 0072.** Repeated Ctrl-Cmd-F attempts left the captured window at 1482×918. Clicking the native green button entered full-screen at 3024×1898. Native full-screen layout is sound; keyboard entry was not verified. No fix was guessed.

## What works

- Start page has a clear heading and two obvious actions, with consistent left alignment.
- Editor, file tree and terminal share Arcade surfaces and amber selection accents.
- The tab row sits below the macOS buttons; no collision in the captured window.
- Ctrl-Shift-G opened the read-only Git Status tab and displayed “Working tree clean.”
- Settings title and application menu use NewVim. No visible Zed product branding appeared on the inspected screens; this is not a full repository identity audit.
- Native full-screen keeps the dock, tree and tab row aligned.

## Evidence

Screenshots are stored on the `botsbox` branch. The before settings image includes a second previously opened folder (`+1`); the after image uses a fresh single-project profile with the same long project name and window dimensions.

- [Start page](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-01-start.png)
- [Editor, file tree and tab/window-button spacing](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-02-editor-tree.png)
- [Git Status](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-04-git-status.png)
- [Settings before](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-05-settings.png)
- [Terminal](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-06-terminal.png)
- [Native full-screen](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-07-native-fullscreen.png)
- [Settings after](https://github.com/GabrielRShamir/newvim-macos/blob/botsbox/files/0071-08-settings-after.png)

## Scope and limitations

- Only production change: `crates/settings_ui/src/settings_ui.rs`, one layout property. No new abstraction, dependency or setting.
- No performance clones consulted: no timed slowness was established.
- Debug build emitted an existing-size linker warning about the unwind table. Release performance and Windows/Linux rendering were not checked.
- This pass does not establish behavior at every window width or with arbitrarily long unbroken project names.

## Validation

- `cargo build --locked -p newvim`: passed before and after.
- `cargo fmt --all -- --check`: passed.
- `cargo clippy --locked -p settings_ui -- -D warnings`: passed.
- `cargo test --locked -p settings_ui --lib`: 27 passed, 0 failed.
- `git diff --check`: passed.
- Native visual check: edit button fully visible; clicking opened `/private/tmp/newvim-0071/after-profile/config/settings.json`.
- Visual verdict: 95/100 for the scoped header correction; larger findings remain on jobs 0072–0073.

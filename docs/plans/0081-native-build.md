# Native build of the approved designs (follow-up to job 0081)

Owner approved on 2026-12-04 (mockups in `docs/design/mockups/start-page/`, on branch bb/0081):
- Settings = `settings2.html` (SETTINGS-BRIEF.md). Start page = BOTH `native.html` and `console.html`, picked by a setting `start_page.style`.
- Owner: "the current build is not at all what we want... still looks like Zed." Goal: the real app looks and works like the mockups.

## Design review fixes that bind every job
- Silkscreen pixel font only at 16/24/32 px, bundled (OFL), never downloaded. Small chips and key labels: IBM Plex Sans caps 11-12 px.
- Every colour is a theme key, in NewVim Arcade and the light theme. Focus ring differs from the amber selection.
- Hostnames as Tailscale gives them (no uppercasing); full paths.
- Status line with a mode pill on every screen, including Console.
- Ledger numbers are real or not shown. Animations follow macOS Reduce Motion.
- Settings is a new crate (workspace tab), not an edit of vendored `settings_ui` (ADR 0001); `settings_ui` stays as "All settings".

## Jobs, in order
1. J1 Arcade foundations: Silkscreen font, `newvim.*` theme keys, light theme, crate `newvim_arcade` (PixelText 16/24/32, KeyChip, ModePill, Scanline), focus ring fix, design README update.
2. J2 Reduce Motion `System` mode read from macOS + status-bar mode pill on start page and Settings.
3. J3 Real ledger counters: crate `newvim_ledger`; count in `BlockedHttpClient::send` and at every process launch; clippy `disallowed-methods` guard for uncounted launches.
4. J4 One Devices model in `newvim_tailnet` shared by start page, Settings and picker: remembered remote folders from WorkspaceDb, state names, re-ask while visible, LastSeen, "just online until looked at". Builds on job 0055.
5. J5 Start page crate `newvim_home`: model + keymap (⌘1-5, ⌘O, ⌘N, ⌘⇧D) + Native renderer. Needs J1, J2, J4.
6. J6 Console renderer + `start_page.style` setting. Needs J5.
7. J7 Settings shell crate `newvim_settings`: `:` command line (`:set` writes settings.json via settings_json and validates against the schema), live file pane with changed-line highlight, broken file not applied, ⌘, opens it. Needs J1, J2.
8. J8 Module rack + Style & keys (reuse newvim_welcome::Style, keymap_editor KeystrokeInput, which-key). Needs J7 and the owner's answer on what "eject" means.
9. J9 Ledger + Devices panels in Settings. Needs J3, J4, J7.

## What the mockups promised that code cannot back yet (show instead)
- Per-module MB: not measured. Show the real app executable size against the ADR 0007 budget; no per-module numbers.
- "Bytes downloaded, ever": not measurable. Show "Downloads: none" without a counter.
- "Processes started, all by you": git starts on its own. Show counts per program.
- Code extensions cartridge: "not in this build".
- Built-in helper sign-in button: undecided (job 0082). Show the sign-in link Tailscale gives, else the terminal command.


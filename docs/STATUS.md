# Status of `integration/consolidate` (2026-12-02)

One branch with all of the day's NewVim work, for review before it goes to `main`.
It is `release/pre-alpha-bundle` plus the Turborepo/CI commit from `baseline/zed-vendor`.
Every other branch from the day is recorded as merged (see the triage below).

## 1. What is in the branch

Base: Zed crates vendored at `ba7c62c`, the app in `crates/newvim`, the split-pane
layout tree in `newvim_panes` (`c00c67c`). Architecture: ADR 0001. Each module is a
Cargo feature of `newvim`, and `--no-default-features` builds the core editor.

| Phase / module | Crates, files | Commits | ADR |
|---|---|---|---|
| 1. Remove AI, telemetry, sign-in, collaboration | core crates; `http_client` is `BlockedHttpClient` only | 8a289e9 | 0002 |
| 2. Module registry, Vim/Helix, which-key, themes, live config files | `newvim_module`, `crates/newvim/src/{modules,config}.rs` | c72a23c | 0001, 0003 |
| 3. Keymap editor, settings window, editing style picker, config importer (Vim/Neovim/Emacs) | `keymap_editor`, `settings_ui`, `newvim_welcome`, `newvim_import` | 6f1167c, a0e2b2f, 2c849f1 | 0003 |
| 3. Key binding playground, `--action` startup flag | `newvim_playground` | 6b13596 | |
| 4. Extensions: data-only extensions from a local folder, live reload, `newvim ext` CLI; WASM grammars opt-in | `newvim_extensions`, `crates/newvim/src/extensions.rs` | 0b1a945, e4a0036 | 0004 |
| 5. Tailscale: list tailnet peers, open a folder on one over SSH; opt-in tsnet helper | `newvim_tailscale`, `newvim_tailnet`, `helpers/newvim-tsnet` | d9d63e5, 35645eb | 0005 |
| 5. Remote server: Zed's `remote_server` ported to run without Zed services | `remote_server`, `scripts/build_remote_server.sh` | d9d1582, ea878cf, 3027a5c | 0005 |
| 6. Org mode: grammar, editing commands, agenda; Markdown outlines | `newvim_org`, `newvim_org_ui`, `tree_sitter_org`, `grammars/src/org` | d9d63e5, 9e4a59d | 0006 |
| 7. Tabs controller (Bonsplit-style policies, `tabs.preset`) and workspace adapter | `newvim_tabs`, `newvim_tabs_ui` | d9d63e5, 1c307b0 | 0008 |
| Size and memory budgets, size-tuned release profile, opt-in language servers | `docs/measurements.md`, `scripts/measure.sh` | 1c307b0, a97d405, cca4af4 | 0007 |
| Quit prompt for unsaved files, hardened importers | | 40950c7 | |
| Design: tab bar corners, traffic-light clearance, scrollbar cursor marker | `ui`, `workspace` | 09d7c76 | |
| Design: NewVim Arcade theme (default dark) and generator, brand assets, app icons, design principles | `assets/themes/newvim`, `scripts/gen_newvim_theme.py`, `docs/design` | a4a209f, 48e677a, d127c6e, 8c509a9, 4a00222 | |
| Pre-alpha `NewVim.app` bundle script | `scripts/bundle_mac.sh`, `docs/release/pre-alpha.md` | 2380080 | |
| Turborepo (Cargo workspaces) and CI | `turbo.json`, `package.json`, `.config/nextest.toml`, `.github/workflows/ci.yml` | 043a558 (merged in 0b70105) | |

## 2. Triage of the leftover commits

These commits were not in `release/pre-alpha-bundle` by patch-id. Each was compared by
content (`git diff release/pre-alpha-bundle <commit> -- <the commit's paths>`). None has
work that the release line lacks, so none was cherry-picked. Their branches are recorded
as merged by `cca6530` (a `-s ours` merge: history kept, tree unchanged).

| Commit | Branch | What it is | Outcome | Why |
|---|---|---|---|---|
| 8e000af | t3/add-tailscale-remote-core | `newvim_tailscale` peer list | Superseded by 35645eb | Release keeps the raw `sshHostKeys` (for `known_hosts` pinning) where 8e000af reduced them to a bool, and picks an IPv4 `ssh_host` |
| c135f7a | t3/add-tailscale-remote-core | `newvim-tsnet` helper + build script | Already in release | Files byte-identical |
| 5ecbdad | t3/add-tailscale-remote-core | ADR 0005 + remote-dev research note | Superseded | Research note identical; release's ADR 0005 is later (adds the `newvim_tailnet` section, answers open questions) |
| 772c0b1 | t3/extension-core-scaffold-research | `newvim_extensions` scan/scaffold + `ext` CLI | Superseded by 0b1a945, e4a0036, 40950c7 | Release adds the guard against a manifest that is not a regular file (a pipe would block the scan) and its test |
| cf028a1 | t3/extension-core-scaffold-research | ADR 0004 + extensions research note | Superseded | Research note identical; release's ADR 0004 adds the integration status |
| d5e1f5c | t3/port-settings-ui | Raw capture of upstream `settings_ui` | Superseded | Intermediate step; fe88a06 trimmed it |
| fe88a06 | t3/port-settings-ui | Settings window on NewVim's core | Already in release (a0e2b2f) | `settings_ui` and `platform_title_bar` trees identical |
| 9366e21 | t3/workspace-tabs-adapter | Workspace adapter for the tabs controller | Superseded by 1c307b0 | Release has the same adapter plus the fix for a double save prompt when closing a pane, and ADR 0008's open decisions |
| 079d282 | t3/add-org-language-grammar | Org grammar, `tree_sitter_org` | Already in release (9e4a59d) | Grammar, parser and `languages` registration identical |
| 03f3cfc | t3/org-mode-tabs-controller | `newvim_org` and `newvim_tabs` without a window | Superseded by d9d63e5, 9e4a59d, 1c307b0 | Release adds the `#+begin_` block guard for tables, `backend_mut`, fuller ADRs 0006/0008 |

Also recorded by the same merge: `t3/polish-tab-bar-corners` and `t3/port-remote-server`,
whose commits are on the release line as cherry-picks (`git cherry` shows only `-`).
`feat/modular-roadmap`, `design/ux-system` and `t3/review-newvim-modular-roadmap` were
already ancestors.

## 3. macOS integration

| Issue | Available in the app | Scope |
|---|---|---|
| #2 | Workspace launcher, local recent projects, session restore, and Finder open events | Startup restores local windows according to `restore_on_startup`. Remote workspaces require an explicit connection. |
| #3 | Project file tree with directory folding and keyboard navigation | Uses the project's existing hidden and ignored file settings. |
| #4 | Terminal panel and terminal tabs | The shell opens in the project directory. Use View > Terminal or Ctrl+backtick. |
| #5 | Image tabs, Markdown preview, and PDF handoff | Use View > Markdown Preview. Local PDFs open in the system reader from the file tab. |
| #6 | Project title, file outline, project symbols, tab switcher, diagnostics and Git reports | [Access and shortcuts](workspace-tools.md). Symbols and diagnostics use available language servers. Git status and diff are read-only snapshots. |
| #7 | NewVim names, links, actions (`newvim::`), project folder (`.newvim`), terminal (`TERM_PROGRAM=newvim`) and task variables (`NEWVIM_*`) | Saved `zed::` bindings, `"Zed"` base keymap, `ZED_*` task variables and `ZED_TERM` still work. `.zed` project folders are no longer read. Settings copy the setting path; no `newvim://` handler yet. |
| #8 | Settings opens on Essentials | Full settings remain searchable. |
| #9 | Installed extensions and native folder install | The catalog is local. Extensions contain data, and WASM grammars still require the opt-in feature. |
| #10 | Visible Arcade Vim mode pills | One Light remains the light theme. Animated splits and further native tab styling are open. |

The draft PR remains the review and CI entry point. The signed local bundle is built with
`scripts/bundle_mac.sh`. See [pre-alpha packaging](release/pre-alpha.md).

## 4. Consolidation baseline verification

Run locally on macOS (Apple silicon, Xcode selected) the way CI runs them, after the fixes
committed on this branch:

| Command | Result |
|---|---|
| `npm ci` | pass |
| `npx turbo run format -- --check` (`cargo fmt --check`) | pass, after `4039f1c` formatted 5 files the release line had left unformatted |
| `npx turbo run check` | pass |
| `npx turbo run lint` (clippy, workspace) | pass, no warnings after `69f47c9` |
| `npx turbo run test` (`cargo nextest run --workspace --exclude file_finder`) | pass: 5952 run, 5952 passed, 13 skipped. Needed `b6f7b8b`: tests still used AI/collab code removed in 8a289e9 and did not compile |
| `npx turbo run build --filter=newvim` / `cargo build -p newvim` | pass |
| `cargo build -p newvim --no-default-features` | pass |
| Launch `target/debug/newvim --user-data-dir <tmp> sample.md` | window opens with the file's tab (and the first-run Editing Style page), then quit |

Follow-up verification restored the file finder suite to CI. Ubuntu's earlier workspace
test link failed with a linker bus error. Hosted jobs now disable Cargo incremental
artifacts and development debug symbols to reduce runner disk usage. After
a second linker bus error, Ubuntu runs the NewVim app and extension tests.
It still checks and lints the workspace and builds the app. macOS and Windows
run the full workspace test suite. Linux and Windows remain non-blocking.

# NewVim design system

Status: draft, Dec 2 2026. Owner: design thread. The visual mock is in [`mock.html`](mock.html). Open it in a browser.

## The idea

The logo is loud on purpose: chunky retro arcade lettering, amber over crimson, on the Vim green diamond. The editor should not be loud. **The brand lives at the edges, and the code gets the quiet middle.**

That gives one rule for every surface: **brand colour is a signal, never a fill.** Amber means "you are here", whether that is the cursor, focus, the active tab, the current line number, or Normal mode. Green, crimson and gold each carry a meaning, listed below. Large areas stay neutral and warm-dark.

## Principles

1. **Keyboard first, mouse welcome.** Every action is reachable from the command palette with its binding shown beside it. Hover states exist, but nothing is hover-only.
2. **Mode is always visible.** The Vim mode pill in the status bar is the most saturated thing on screen. Changing mode changes its colour, not the layout.
3. **One accent per meaning.** A colour carries one job across the whole app (see [Semantic colour](#semantic-colour)). The gutter, the status bar and the file tree agree on what amber, green and crimson mean.
4. **Calm by default, loud on purpose.** Retro flavour such as pixel headings, chunky mode pills, scanlines and the logo appears on the start page, Settings, About, empty states and mode pills. It never appears behind code.
5. **Native macOS manners.** Real traffic lights, system menus, standard shortcuts (⌘, for Settings, ⌘⇧P for the palette) and the system font-smoothing defaults. NewVim should not feel like a web app.
6. **Accessible contrast is a test, not a hope.** `scripts/gen_newvim_theme.py` fails if body text or any syntax colour drops below WCAG 4.5:1 on the editor background, or dim UI text below 3:1.
7. **Themes are data.** Every colour is a theme key, so user themes and extensions restyle everything. NewVim adds no hard-coded colours.

## Tokens

These are sampled from the three logo drafts and then lifted where needed so they stay legible as text.

| Token | Hex | Role |
|---|---|---|
| `ink` | `#0f0d11` | Title bar, the deepest chrome, text on amber |
| `editor` | `#141217` | Editor and terminal background |
| `surface` | `#1b181e` | Panels, tab bar, status bar |
| `elevated` | `#241f27` | Palette, popovers, menus |
| `hover` / `active` | `#2c2630` / `#372f3a` | Element states |
| `border` / `border_variant` | `#2f2832` / `#231e26` | Dividers |
| `text` / `text_muted` / `text_dim` | `#e2e2e8` / `#a3a1ad` / `#6f6c7a` | Text hierarchy |
| `editor_fg` | `#cfcfd8` | Code default |
| **`amber`** | `#fcb43c` | Primary accent: cursor, selection, active line number, Normal mode, functions |
| `gold` | `#fcd848` | Numbers and constants, warnings, search matches |
| **`crimson`** | `#e0485e` | Keywords, errors, deletions. `crimson_deep` `#a81830` is used as a fill only, for Visual mode |
| **`green`** | `#5fd16a` | Strings, success, additions. `vim_green` `#007818` (the logo's shadow green; the face green `#009024` fails contrast with white text) is used as a fill only, for Insert mode |
| `cyan` | `#6cc4d8` | Types, info, links: the one cool colour, for balance |
| `violet` | `#b48cf0` | `self` and special variables, used sparingly |

The **source of truth** is the `DARK` and `LIGHT` dicts in `scripts/gen_newvim_theme.py`. Change a token there and re-run the script, which writes `assets/themes/newvim/newvim.json`. Do not hand-edit the JSON. The script refuses to write if any text, pill, chip or focus ring fails its contrast check in either theme.

**NewVim Arcade Light** is a true light theme (decision D037) and the default light theme. It darkens amber, gold and the syntax colours until they read as text on white, and keeps the bright logo amber (`amber_fill`, `gold_fill`) for fills: selection, mode pills, matches.

### Semantic colour

| Meaning | Colour |
|---|---|
| You are here: cursor, selection, current line, active tab | amber |
| Keyboard focus ring | the text colour at 70%, so it never looks like the amber selection beside it |
| Added, success, Insert mode | green |
| Removed, error, Visual mode | crimson |
| Changed, warning, matches | gold / amber |
| Info, types, links | cyan |

### Vim mode pills

| Mode | Background | Text |
|---|---|---|
| NORMAL | `amber` | `ink` |
| INSERT | `vim_green` | white |
| VISUAL, VISUAL LINE, VISUAL BLOCK | `crimson_deep` | white |
| REPLACE | `gold` | `ink` |
| Helix NORMAL / SELECT | `amber` / `crimson_deep` | `ink` / white |

Yank flash: `amber` at 25% alpha. Helix jump labels: `gold`.

These ship as theme data. `crates/vim`'s `ModeIndicator` (vendored on feat/modular-roadmap) already draws a rounded pill whenever `vim.<mode>.background` is set, so no Rust changes are needed. The generator asserts 4.5:1 contrast on every pill.

## Typography

- UI: IBM Plex Sans (bundled as `.ZedSans`) at 13–14 px. Use SemiBold for the active tab and headings only.
- Code: Lilex (bundled as `.ZedMono`), the buffer default. Ligatures stay on.
- Pixel type: **Silkscreen** (bundled in `assets/fonts/silkscreen`, SIL Open Font License, never downloaded). Allowed in live UI for headings on the start page, Settings and About, and only at **16, 24 or 32 px**: it is drawn on an 8 px grid and smears at other sizes. `newvim_arcade::PixelText` takes a `PixelSize` enum, so no other size can be asked for. Never for body text, code, or anything under 16 px.
- Small labels (key chips, mode pills, counters): IBM Plex Sans caps at 11–12 px (`newvim_arcade::KeyChip`, `ModePill`).

### NewVim screen colours

The start page, Settings and Console draw only from theme keys, so they follow both NewVim themes and any user theme. A theme that leaves a key out gets the nearest standard key (`crates/theme_settings/src/schema.rs`).

| Key | Used for | Falls back to |
|---|---|---|
| `newvim.desk.background` | Backdrop behind the panels | `background` |
| `newvim.well.background` | Sunken wells: command line, file pane | `editor.background` |
| `newvim.cartridge.background` / `.border` | Module cartridges in the Settings rack | `element.background` / `border` |
| `newvim.title.foreground` | Pixel headings | `text.accent` |
| `newvim.key_chip.background` / `.foreground` / `.border` | Shortcut chips | `element.background` / `text.muted` / `border.variant` |
| `newvim.scanline` | Scanline sweep stripes (translucent) | `text.accent` at 30% |
| `newvim.bezel.background` / `.foreground` | Console bezel | `surface.background` / `text` |
| `newvim.crt.background` | Console screen | `editor.background` |
| `newvim.changed_line.background` | Lines a settings change just wrote | `editor.document_highlight.write_background` |

Run the **Show Arcade Swatches** command (`newvim::ShowArcadeSwatches`) to see every piece and key in the current theme.

## Motion

- 120 ms ease-out for popovers and the palette. Mode changes are instant, because Vim users read mode at keystroke speed.
- Cursor blink is on and the blink is not animated, to stay true to the terminal.
- No decorative motion inside the editor pane.
- Scanline sweeps (`newvim_arcade::Scanline`) step in 14 jumps over 850 ms, once per event. Under Reduce Motion they do not run at all.

## Brand surfaces

The brand is **pixel art only**. The earlier smooth, bevelled logo drafts are retired. The source files are in [`brand/`](brand/).

| Surface | Asset | Treatment |
|---|---|---|
| App icon | Light: `brand/concepts/icon-cream.png`. Dark: `brand/concepts/icon-graphite.png` | `scripts/make_app_icon.py` cuts each body out of its concept, fits it to the macOS grid (an 824 px body on a 1024 canvas), and writes `brand/app-icon-1024.png`, `brand/app-icon-dark-1024.png` and `brand/AppIcon.icns` (light only). The Midnight and Platinum concepts are kept as alternates. |
| Workspace launcher | None | File actions and recent projects share a compact layout, with project names above their locations |
| About | `brand/logo-stacked.png` ("NEW" over "Vim") | Centred, with the version shown below it in `text_muted` |
| Empty pane | none | A dim monochrome diamond (`text_dim`) and the palette hint `⌘⇧P` |

Scale pixel art with nearest-neighbour at integer multiples when it is shown in the UI, so it never looks blurry. The source PNGs are AI upscales with soft edges, so a hand-cleaned or vector-traced pass is worth doing before release.

## Implementation map (R&D)

What already exists, how to ship each piece, and who owns the files. Other threads are active, so the ownership column says where this work stops and hands off.

| Piece | Mechanism | Status | Files / owner |
|---|---|---|---|
| NewVim Arcade theme | Every `*.json` under `assets/themes/` is auto-loaded (`theme_settings::load_bundled_themes`) | **Done on this branch** | `assets/themes/newvim/`, generator in `scripts/`, loader test in `crates/theme_settings/tests/newvim_theme.rs`. All new files. |
| Make it the default | `"theme": { "dark": "NewVim Arcade" }` in `assets/settings/default.json` | Hand off | `default.json` is edited on several branches. Change it at integration time. |
| Light variant | Second entry in the same family | **Done:** NewVim Arcade Light, the default light theme | Generator only |
| Mode pill colours | `vim.<mode>.background` / `.foreground` theme keys, read by `crates/vim/src/mode_indicator.rs` | **Done (data only)** | Theme JSON only. Visible once feat/modular-roadmap (which carries `crates/vim`) merges and the theme is selected. |
| App icon + `.app` | `[package.metadata.bundle]` in `crates/newvim/Cargo.toml` pointing at `docs/design/brand/AppIcon.icns` | Icon **done**, bundle not started | `crates/newvim/Cargo.toml` is hot, so the bundle metadata is added at integration. |
| Workspace launcher | Empty-pane hook `workspace::LaunchpadPage` | Available. About art is a separate surface | `crates/newvim/src/home.rs` |
| Tab bar polish | `crates/ui/src/components/tab*.rs` | In flight elsewhere | t3/polish-tab-bar-corners |

### App icon recipe

gpui has no runtime dock-icon API, so the icon has to come from a bundle. Upstream Zed uses a `cargo-bundle` fork with `icon = ["resources/app-icon@2x.png", "resources/app-icon.png"]` (1024 and 512 px).

```sh
S=AppIcon.iconset; mkdir -p "$S"
for s in 16 32 128 256 512; do
  sips -z $s $s icon-1024.png --out "$S/icon_${s}x${s}.png"
  sips -z $((s*2)) $((s*2)) icon-1024.png --out "$S/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$S" -o AppIcon.icns
```

## Shipping flow

The design work lands in this order. Each step names who runs it, so this thread never edits files another thread is changing.

| # | Step | Owner | Done when |
|---|---|---|---|
| 1 | **Freeze the design branch.** Commit `design/ux-system` as small commits: theme and generator, loader test, brand assets and icon script, docs. | design | `git log` shows the commits and the loader test passes |
| 2 | ~~**Pick icon appearances.**~~ **Done Dec 2:** Cream is light, Graphite is dark. A `.icns` file holds only one appearance, so the macOS 27 dark variant needs an Icon Composer `.icon` file (or an asset catalog) compiled with `actool` into the bundle. That happens in step 4. | user decided, design built | `app-icon-1024.png` and `app-icon-dark-1024.png` exist |
| 3 | **Hand off to integration.** Open a PR from `design/ux-system` into `feat/modular-roadmap`. It only adds files, so it merges cleanly. | design opens, main thread merges | PR merged |
| 4 | **Wire the hot files** in one integration commit: the `"dark": "NewVim Arcade"` default in `assets/settings/default.json`, bundle metadata in `crates/newvim/Cargo.toml` plus `scripts/bundle_mac.sh`. **Bundle part done on `release/pre-alpha-bundle`:** the Arcade default, plus `scripts/bundle_mac.sh` → `target/release/bundle/NewVim.app` with the light and dark icon compiled by `actool`. Bundle metadata lives in the script, not `Cargo.toml`. See [`docs/release/pre-alpha.md`](../release/pre-alpha.md). | main thread, or design once it is quiet | App launches in Arcade and `NewVim.app` shows the icon |
| 5 | **Verify in the real app.** Screenshot each Vim mode pill, the palette, the welcome screen and the Dock icon, and compare them with `mock.html`. | design | Screenshots attached to the PR. Mismatches are filed or fixed |
| 6 | **Polish.** Hand-clean or vector-trace the pixel art, then build the light theme (open question 3). | design | Later |

## Open questions

1. Should the default dark theme be NewVim Arcade, or should One Dark stay the default and Arcade be opt-in?
2. ~~Which logo is canonical?~~ Decided Dec 2: pixel art only. The monogram is the app icon, the wordmark is brand artwork, and the stacked logo is reserved for About.
3. ~~Should the light theme be a true light theme, or a "paper" variant?~~ Decided Dec 4 (D037): a true light theme.

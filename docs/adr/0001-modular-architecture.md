# ADR 0001: An editor made of switchable modules

Status: accepted (2026-12-02). Decisions marked *(orchestrator)* were made by the
orchestrating thread on the user's behalf and can be revisited.

## Decision

NewVim is a small core plus modules. A module is one crate that exposes one value:

```rust
// crates/newvim_module
pub struct Module {
    pub name: &'static str,     // "vim", "org", "tailscale", ...
    pub summary: &'static str,  // one line, shown in the module list
    pub init: fn(&mut App),     // registers actions and settings
    pub keymap: Keymap,         // None | Asset("keymaps/vim.json") | Inline("[...]")
    pub is_active: fn(&App) -> bool, // whether its keymap applies right now
}
```

- `crates/newvim` is the only place that decides which modules exist in a build. Each
  module is an optional dependency behind a Cargo feature of the same name, collected
  in `crates/newvim/src/modules.rs`. `cargo build -p newvim --no-default-features`
  is the lean build: core editing only.
- A module never reaches into another module. Shared behaviour goes into the core
  (`editor`, `workspace`) or a shared crate (`newvim_org` serves Org and Markdown
  outlines through its `Flavor`).
- First-party modules follow the `newvim_panes` template: a small interface, generic
  where possible, and tests that run without a window. UI is a thin layer on top.
- Vendored Zed crates that act as modules (`vim`, `which_key`, `settings_ui`,
  `keymap_editor`) are wrapped by a `Module` value in `modules.rs`; they are not edited
  to know about the interface.
- User key bindings always load after module keymaps, so users override modules.

## Modules in the default build

| Feature | Crate(s) | What it adds |
|---------|----------|--------------|
| `syntax` | `languages/load-grammars` | Tree-sitter grammars for the built-in languages |
| `vim` | `vim` (vendored) | Vim and Helix modal editing |
| `which-key` | `which_key` (vendored) | What the next key can do |
| `theme-selector` | `theme_selector` (vendored) | Theme pickers with live preview |
| `keymap-editor` | `keymap_editor` (vendored) | Key bindings window |
| `settings-ui` | `settings_ui` (vendored) | Settings window with search |
| `welcome` | `newvim_welcome` | Editing style picker |
| `playground` | `newvim_playground` | Key binding playground |
| `import` | `newvim_import` | Vim, Neovim and Emacs config importer |
| `extensions` | `newvim_extensions` | Data-only extensions from a local folder |
| `tailscale` | `newvim_tailscale`, `newvim_tailnet` | Open a folder on another device |
| `org` | `newvim_org`, `newvim_org_ui`, `tree_sitter_org` | Org mode; outlines for Markdown |
| `tabs` | `newvim_tabs`, `newvim_tabs_ui` | Tab and pane policies (`tabs.preset`) |

Off by default: `wasm-grammars` (WASM grammars from extensions; adds wasmtime).

## Core boundary

The core contains no network code. `http_client` stays as a trait with
`BlockedHttpClient` as the only implementation linked into the app. Networking exists
only in the optional `tailscale` module (ADR 0005).

## Standing decisions

1. *(orchestrator)* Tailscale uses the installed Tailscale (LocalAPI) when present. A
   Rex-style `tsnet` Go helper is a separate, opt-in, downloadable component so the core
   binary stays small.
2. *(orchestrator)* Tailscale's first job is remote editing over the tailnet (Zed's
   remote-dev over Tailscale SSH). Peer-to-peer collaboration comes later.
3. *(orchestrator)* The vendored baseline is commit `ba7c62c`; upstream re-syncs are
   git merges.
4. Language servers are never downloaded. A server runs only if it is enabled in
   settings and found on `PATH` (ADR 0007).

## Out of scope

- A stable public plugin ABI for native code. Code extensions are WASM only (ADR 0004).
- Loading or unloading modules at runtime. A module is compiled in or not; whether it is
  *active* is the module's own setting (for example `vim_mode`).

## ADR index

| ADR | Phase |
|-----|-------|
| 0002 | Remove AI, telemetry, sign-in, collaboration |
| 0003 | Configuration without Lua |
| 0004 | Extensions in three levels |
| 0005 | Tailscale |
| 0006 | Org mode |
| 0007 | Size and memory budgets |
| 0008 | Tabs controller |

# ADR 0003: Configuration without Lua

Status: accepted (2026-12-02). Phase 2 of the roadmap.

## Decision

NewVim is configured by data, never by a program.

- **One settings file**, `settings.json` (JSON with comments), created with comments on
  first launch. **One keymap file**, `keymap.json`. A **`keymaps/` folder** next to them
  holds extra keymap files (imported configs, keymap packs from extensions); they load in
  name order before `keymap.json`, so the user's own file always wins.
- All of them are **watched**. Saving applies the change at once. A file with a mistake
  is not applied and the error is shown as a notification; the previous state stays.
- Every setting is also in the **Settings window** with search (`settings_ui`), and
  every binding in the **Key Bindings window** (`keymap_editor`), which rebinds by
  recording keys. Both edit the same two files.
- **Editing style** is a choice of four, not a config language: Standard (VS Code-like),
  Vim, Helix, Emacs. It is offered on first launch with a live practice buffer and can
  be changed at any time. It only sets `base_keymap`, `vim_mode` and `helix_mode`.
- **Importers** read other editors' configs and write NewVim settings and a keymap file.
  Lua is scanned for a few literal statement shapes and never run. Whatever could not be
  translated is listed, line by line.

Config lives in `~/.config/newvim` (macOS, Linux) or `%APPDATA%\NewVim` (Windows).
`--user-data-dir DIR` moves settings, key bindings and state under `DIR`.

## Key binding load order

1. Built-in default keymap for the OS.
2. Base keymap of the chosen style (`vscode`, `emacs`, `jetbrains`, ...).
3. Each active module's keymap, in module order (Vim/Helix only while that mode is on).
4. OS-specific overrides.
5. `keymaps/*.json`, sorted by name.
6. `keymap.json`.

Later wins. A reload happens when a file changes or when the editing style changes.

## Interfaces

```rust
// crates/newvim_module: see ADR 0001
pub struct Module { name, summary, init, keymap, is_active }

// crates/newvim_import: no editor types, never executes input
pub fn import(source: Source, text: &str) -> Import;   // Source: Vim | Lua | Emacs
pub struct Import { settings, keymap, skipped }        // skipped: line, text, reason

// crates/newvim_welcome
pub enum EditingStyle { Standard, Vim, Helix, Emacs }
impl EditingStyle {
    pub fn current(cx: &App) -> Self;
    pub fn apply(self, settings: &mut SettingsContent);
}
```

## Modules added in this phase

| Feature | Crate | Notes |
|---------|-------|-------|
| `vim` | `vim` (vendored) | Vim and Helix. Edit predictions and follow hooks removed. |
| `which-key` | `which_key` (vendored) | |
| `theme-selector` | `theme_selector` (vendored) | Telemetry removed. |
| `keymap-editor` | `keymap_editor` (vendored) | Search, rebind by recording, conflict display. |
| `settings-ui` | `settings_ui` (vendored) | AI, collaboration and sign-in pages removed. |
| `welcome` | `newvim_welcome` | Editing style picker with practice buffer. |
| `playground` | `newvim_playground` | Press a key: what it does and where it is bound. |
| `import` | `newvim_import` + UI in the app | Vim, Neovim, Emacs. |

## Out of scope

- Executing any configuration: no Lua, no Vim script, no Emacs Lisp.
- Plugin-manager declarations, autocommands, functions. They are reported as skipped.
- Per-project keymaps.
- A "disabled modules" list at runtime. A module is compiled in or out; whether it is
  active is its own setting.

# ADR 0004: Extensions

Status: accepted (2026-12-02). Research: `docs/research/extensions.md`.

## Decision

Extensions come in three levels.

- **(a) Settings and key bindings.** Already exists: `settings.json`, `keymap.json`,
  `keymaps/` (ADR 0003).
- **(b) Data-only extensions.** Folders of files with no code: themes, icon themes,
  languages (config plus tree-sitter queries over a built-in grammar), snippets, keymap packs
  and tasks. They are loaded from a local extensions folder. There is nothing to publish and
  nothing to download.
- **(c) Code extensions.** Zed's sandboxed WASM extension system (`extension_host`), behind
  an optional Cargo feature. The WASM runtime is created only when a code extension is
  installed. Default: off, and the port is deferred (see below).

Making an extension must be easy. `newvim ext new` scaffolds one, edits reload live, and the
local folder needs no publishing.

## Folder layout

One directory per extension inside the extensions folder. The default is
`~/.config/newvim/extensions` (next to `keymaps/`, since users edit these files); the app
passes it in. Zed's conventions are kept, so a Zed theme or snippet extension works when
dropped in:

```
my-ext/
  extension.toml            Zed's manifest: id, name, version, schema_version, authors, description
  themes/*.json             theme families (Zed format)
  icon_themes/*.json        icon themes
  languages/<name>/         config.toml + *.scm queries (+ optional tasks.json, as in Zed)
  snippets/*.json           file stem = language, snippets.json = all languages
  snippets.json             Zed's root snippets file; the manifest's `snippets` key is honoured too
  keymaps/*.json            NewVim: keymap packs, loaded after ~/.config/newvim/keymaps/*.json, before keymap.json
  tasks.json                NewVim: tasks for every project
```

An extension is **code** level if it has `extension.wasm`, `Cargo.toml` or a `grammars/`
folder, or a non-empty manifest key `lib`, `grammars`, `language_servers`,
`debug_adapters`, `debug_locators`, `context_servers`, `slash_commands` or
`language_model_providers`. Otherwise it is **data** level. Without (c), code-level
extensions are listed with the reason and not loaded.

The manifest is read with a small serde struct plus a `toml::Table`, not the vendored
`extension` crate. That crate depends on `gpui`, `language`, `lsp`, `dap`, `fs`, `task`,
`http_client` and the wasm encoders (`crates/extension/Cargo.toml`), which would make this
crate as heavy as the editor. Only five fields and the presence of the code keys are needed.

## `newvim_extensions` (crate, no gpui)

```rust
pub const MANIFEST: &str = "extension.toml";

pub fn scan(extensions_dir: &Path) -> io::Result<Scan>;     // missing folder = empty scan
pub struct Scan { pub extensions: Vec<Extension>, pub errors: Vec<ScanError> }
impl Scan { pub fn changes_since<'a>(&'a self, old: &'a Scan) -> Changes<'a>; }
pub struct Changes<'a> { pub added: Vec<&'a Extension>, pub removed: Vec<&'a Extension>,
                         pub changed: Vec<(&'a Extension, &'a Extension)> } // (old, new)
impl Changes<'_> { pub fn is_empty(&self) -> bool; }

pub struct Extension { pub id: String, pub name: String, pub version: String,
                       pub description: Option<String>, pub authors: Vec<String>,
                       pub dir: PathBuf, pub level: Level, pub files: Files, /* fingerprint */ }
pub enum Level { Data, Code(&'static str) }                  // Code names the key or file
pub struct Files { pub themes: Vec<PathBuf>, pub icon_themes: Vec<PathBuf>,
                   pub languages: Vec<PathBuf>, pub snippets: Vec<PathBuf>,
                   pub keymaps: Vec<PathBuf>, pub tasks: Option<PathBuf> }
pub struct ScanError { pub dir: PathBuf, pub reason: String } // impl Display

pub enum Kind { Theme, Language, Snippets, Keymap, Tasks }
pub fn scaffold(extensions_dir: &Path, name: &str, kinds: &[Kind]) -> io::Result<PathBuf>;

pub fn run_cli(args: &[String], default_dir: &Path, out: &mut dyn Write) -> i32;
```

- A broken extension (no manifest, bad TOML, missing `id`/`name`/`version`, a duplicate id,
  or a declared snippets path that is missing or leaves the folder) becomes a `ScanError`.
  The scan goes on.
- Change detection hashes the manifest and every contributed file's path and contents, so
  edits, added files and removed files all count. An extension that breaks is reported as
  removed.
- `scaffold` checks the name (lowercase letters, digits, dashes, starting with a letter),
  refuses an existing folder and removes its own half-written folder on failure. It writes a
  manifest and one commented example per kind: a dark theme, a language over the built-in
  JSON grammar with `highlights.scm`, a global snippet, an `Editor` key binding and an
  `echo` task. Each example was checked against the editor's own parsers
  (`deserialize_user_theme`, `LanguageConfig::from_toml`, a tree-sitter query against the JSON
  grammar, `VsSnippetsFile` + `file_to_snippets`, `KeymapFile::parse`, `TaskTemplates`).
- Dependencies: `serde`, `toml`. Dev-dependencies: `tempfile`, `serde_json_lenient`.

## CLI

`main` calls `newvim_extensions::run_cli(&args_after_ext, &extensions_dir, &mut stdout)` and
exits with its code before the UI starts.

```
newvim ext new <name> [--theme] [--language] [--snippets] [--keymap] [--tasks] [--dir PATH]
newvim ext list        id version  data|code (reason)  path, then "broken  path: reason"
newvim ext path        prints the extensions folder
```

Exit codes: 0 for success, 1 for an error (printed as `error: ...`), 2 for bad usage (usage
is printed).

## Applying and live reload (for the integrator)

There is one watcher on the extensions folder (`fs.watch`, 100 ms). On each event batch the
app runs `scan` in the background and then `changes_since`. On the main thread it undoes
`removed` and the old side of `changed`, applies `added` and the new side of `changed`, and
shows `errors` as notifications. It calls the registries directly. The `extension` crate's
proxies are not wired up here. The call sequences are in the research note, section 1:

- themes: `load_user_theme` + `reload_theme`
- languages: `update_extension_languages`
- snippets: `register_snippets`, and `"{}"` to remove
- keymaps: one more input to `reload_keymaps`
- tasks: needs `TaskStore::update_user_tasks` made public

## Recommendation on (c)

**Default-off, deferred.** Measured with two release builds of `newvim` (same commit;
`release` profile): the WASM runtime that tree-sitter's `wasm` feature pulls in (wasmtime and
cranelift) costs **8.8 MB as built and 6.7 MB stripped (6.8 %)**, 132.4 → 123.6 MB and
98.5 → 91.8 MB. A full extension host would add `wasmtime-wasi`, the component model and
about 6,600 lines of WIT host on top of that (not measured). Today that runtime ships in every
build and its engine is created on the first parse, although nothing loads a WASM grammar.

1. Next step: make tree-sitter `wasm` an optional `wasm-grammars` feature, off by default.
   It is about 20 lines in `crates/language` plus four manifests; research section 2 has the
   details.
2. Port `extension_host` as a `code-extensions` feature (which turns on `wasm-grammars`) only
   when there is a concrete need, such as language servers from extensions. Leave out its
   registry client, telemetry, `client`, `cloud_api_types`, `gpui_tokio` and the headless
   host. Construct it only when `scan` finds a `Level::Code` extension.

## Out of scope

- A registry, downloads, auto-update, publishing, ratings and accounts.
- Compiling grammars or Rust extensions inside NewVim.
- Extension settings UI. Extensions are folders; `newvim ext list` and the notifications
  are the UI for now.

## Open questions

1. Should extension themes whose names collide with bundled themes be refused (removing a
   theme removes by name), or namespaced?
2. Extension-level `tasks.json` needs a small vendored change (`update_user_tasks` made
   public). Is that acceptable, or should tasks be limited to Zed's per-language
   `languages/<x>/tasks.json`?
3. Snippet removal uses a `"{}"` re-registration. Is a one-line `unregister` in
   `snippet_provider` acceptable?
4. Should a language whose `grammar` is not built in be rejected at scan time? That needs
   the native grammar list, which is in a gpui-side crate. The alternative is to report it
   when it is applied.

## Status of the integration (2026-12-02)

Done and checked in the running app:

- `crates/newvim/src/extensions.rs` (Cargo feature `extensions`, on by default) scans
  `<config>/extensions`, applies themes, icon themes, languages (built-in grammars),
  snippets and keymaps, and watches the folder. A change unloads and reloads only the
  extensions that changed. Checked: a scaffolded theme applies at startup, and saving an
  edit to its JSON recolours the open window.
- `newvim ext new <name> [--theme] [--language] [--snippets] [--keymap] [--tasks]`,
  `newvim ext list`, `newvim ext path`.
- A theme or icon theme whose name collides with an existing one is refused (unloading
  removes by name and would take the built-in one with it). Problems are shown in one notification.
- WASM grammars are behind the `wasm-grammars` feature, off by default: 6.7 MB of the
  stripped binary. Without it the app has no `wasmtime` in its dependency tree.

Not done:

- Code extensions (level c). Deferred on the measured cost and the size of the port; see
  "Recommendation" above. This is an open decision for the user.
- Extension-wide `tasks.json`: `TaskStore::update_user_tasks` is not public. Tasks inside a
  language folder (`languages/<name>/tasks.json`, Zed's convention) do load. The scaffold
  still writes a top-level `tasks.json` for `--tasks`; the app reports it as unsupported.
- An extensions list in the UI. `newvim ext list` is the only listing.

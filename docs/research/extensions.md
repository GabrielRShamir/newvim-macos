# Research: extensions

Date: 2026-12-02, at commit 6f1167c. Input for ADR 0004.

Paths without a prefix are in this repo. `U/` is upstream Zed at
`upstream/zed` in the roadmap checkout (commit e09d1f0), read-only.

## 0. What is already wired up here

`crates/extension` (manifest types, proxy traits) is vendored; `extension_host`,
`theme_extension` and `language_extension` are not. The proxy traits in
`crates/extension/src/extension_host_proxy.rs` have one registrant here, snippets
(`crates/snippet_provider/src/extension_snippet.rs:11-13`). Theme, grammar and language proxy
calls find no registrant and do nothing (`extension_host_proxy.rs:149-152`, `:245-250`). So
NewVim should call the registries directly, as below, and skip the proxy layer.

## 1. Applying data-only contributions

All calls run on the main thread with `cx: &mut App`, after file contents were read on a
background task. `newvim_extensions::scan` gives the paths.

### Themes

- `theme_settings::load_user_theme(&ThemeRegistry, &[u8])` `crates/theme_settings/src/theme_settings.rs:228`
  parses (`deserialize_user_theme` `:236`, `serde_json_lenient`, comments allowed) and calls
  `ThemeRegistry::insert_theme_families` `crates/theme/src/registry.rs:149`. Same name
  overwrites.
- The active theme is not re-resolved when the registry changes; the settings observer only
  reacts to settings changes (`theme_settings.rs:131-142`). Call
  `theme_settings::reload_theme(cx)` `theme_settings.rs:188` afterwards. Zed does the same
  for `~/.config/zed/themes` (`U/crates/zed/src/main.rs:2423-2454`).

**Apply:** `load_user_theme(&ThemeRegistry::global(cx), &bytes)?; reload_theme(cx);`
**Undo:** names = `deserialize_user_theme(&old_bytes)?.themes[*].name`;
`ThemeRegistry::remove_user_themes(&names)` `registry.rs:182`; `reload_theme(cx)`.
Keep the names from load time; the file may already be gone. Removing by name also removes a
bundled theme with the same name, so refuse extension themes whose names collide with
bundled ones.

### Icon themes

**Apply:** `ThemeRegistry::load_icon_theme(path, icons_root_dir, bytes)` `registry.rs:267`
with `icons_root_dir` = the extension folder (icon paths in the file are relative to it),
then `theme_settings::reload_icon_theme(cx)` `theme_settings.rs:195`.
**Undo:** `remove_icon_themes(&names)` `registry.rs:253` (clears the loaded one too,
`:256-258`), then `reload_icon_theme(cx)`. Names come from
`theme::deserialize_icon_theme` `crates/theme/src/theme.rs:315`.

### Languages (no grammar compiling)

- `LanguageRegistration { name, grammar_name, matcher, hidden, load }`
  `crates/language/src/language_registry.rs:45-52`; `load` returns a `LoadedLanguage`
  `:160-166` (config, queries, optional context provider).
- `LanguageRegistry::update_extension_languages(&[LanguageName], &[Arc<str>], Vec<LanguageRegistration>)`
  `:468-530` removes and registers in one step and bumps the reload count so open buffers
  re-highlight (`:522-528`). It reports `Registered`/`Rejected` per language (`:55-66`).
- `remove_languages(&[LanguageName], &[Arc<str>])` `:229-235` is the same call with no
  registrations. It only removes extension-origin languages
  (`crates/language/src/available_languages.rs:182-196`) and non-native grammars
  (`language_registry.rs:514-516`).
- Loader: copy upstream's `load_plugin_language` `U/crates/extension_host/src/extension_host.rs:2373-2411`:
  `LanguageConfig::from_toml` `crates/language_core/src/language_config.rs:154`
  (`FILE_NAME = "config.toml"` `:151`); queries by exact file name
  (`crates/language_core/src/queries.rs:9-30`) assembled with `LanguageQueries::from_files`
  `queries.rs:134` (upstream `load_plugin_queries` `extension_host.rs:2431-2448`); an
  optional `tasks.json` in the language folder becomes a `ContextProviderWithTasks`
  (`extension_host.rs:2386-2397`, struct at `crates/project/src/task_inventory.rs:1140`).
- **Built-in grammar** (`grammar = "json"`): native grammars are listed in
  `crates/grammars/src/grammars.rs:20-` and registered by `crates/languages/src/lib.rs:38-39`
  (feature `load-grammars`). `get_or_load_grammar` returns a native grammar at once
  (`language_registry.rs:934-941`). No WASM involved. This is what `newvim ext new --language`
  scaffolds; its query was checked to compile against the JSON grammar.
- **Missing grammar**: registration does not check it. Loading fails with
  `no such grammar {name}` (`language_registry.rs:984`), propagated by `load_language`
  (`:805-808`). How the buffer falls back was not verified; the app should check
  `grammar_name` against the native list at apply time and report it.
- A language whose name equals a built-in one is rejected (`available_languages.rs:70-79`,
  `language_registry.rs:497-503`).

**Apply:** `languages.update_extension_languages(&[], &[], registrations)`.
**Undo / reload:** `languages.update_extension_languages(&old_names, &[], new_registrations)`
(or `remove_languages(&old_names, &[])`).

### Snippets

- `SnippetRegistry::register_snippets(&self, file_path: &Path, contents: &str)`
  `crates/snippet_provider/src/registry.rs:43-60`, keyed by path. The file stem is the
  language name, `snippets` means every language (`crates/snippet_provider/src/lib.rs:27-33`).
- Lookups happen at completion time (`lib.rs:212-245`), so no notification is needed.
- There is no remove call. Registering `"{}"` for the path empties it (`registry.rs:56-57`,
  `VsSnippetsFile` is a flattened map, `format.rs:7-10`). A parse error returns before the
  map changes (`registry.rs:45-47`), so a broken edit keeps the last good snippets.

**Apply:** `SnippetRegistry::global(cx).register_snippets(&path, &contents)?`.
**Undo:** `register_snippets(&path, "{}")`. A one-line `unregister` in `registry.rs` would be
cleaner; that is a vendored edit for the integrator to decide.

### Tasks

- Zed extensions only contribute tasks per language (`languages/<x>/tasks.json`, above).
- Global tasks come from `paths::tasks_file()` (`crates/paths/src/paths.rs:294-297`), watched
  in `crates/project/src/project_settings.rs:872-880` and `:1410-1448`, which calls
  `TaskStore::update_user_tasks` (`:1428-1433`) →
  `Inventory::update_file_based_tasks` (`crates/project/src/task_inventory.rs:761`).
  `update_user_tasks` is `pub(super)` (`crates/project/src/task_store.rs:271`).
- So an extension-level `tasks.json` (NewVim's addition) has no public entry point. Smallest
  route: make `update_user_tasks` public (or add `update_extension_tasks`) and call it with a
  distinct source path per extension: `TaskSettingsLocation::Global(ext_dir/tasks.json)`.
  Format is `task::TaskTemplates` (`crates/task/src/task_template.rs:141`), parsed with
  `serde_json_lenient`.

**Apply:** `task_store.update_user_tasks(Global(path), Some(&contents), cx)`.
**Undo:** the same with `None`/empty contents for that path.

### Keymaps (NewVim addition)

ADR 0003's loader already merges `keymaps/*.json` (`crates/newvim/src/config.rs:154`
`reload_keymaps`, watched at `:96-105`). Extension keymap files become one more input list,
loaded right after `keymaps/*.json` and before `keymap.json`; a change calls `reload_keymaps`.

## 2. Grammars and the WASM runtime

**How wasmtime gets in.** `cargo tree -p newvim -i wasmtime`: the only path is
`tree-sitter` (git rev cf5d3a63) feature `wasm` → `wasmtime-c-api` →
`wasmtime-c-api-impl` → `wasmtime` with `cranelift`, `gc`, `runtime`. `wasmtime-wasi` is not
in the app's graph. The root `[workspace.dependencies]` entries for `wasmtime`
(`Cargo.toml:706`) and `wasmtime-wasi` (`:718`) have no consumer.

**Where `wasm` is enabled** (not optional anywhere):
`crates/language/Cargo.toml:76`, `crates/languages/Cargo.toml:64` and `:85`,
`crates/migrator/Cargo.toml:22`, `crates/multi_buffer/Cargo.toml:44`, and
`crates/grammars/Cargo.toml:61` (test-support only). No crate has a feature for it, so it
cannot be switched off by flipping a feature.

**Code that needs it**, all in `crates/language`, none behind `cfg`:
- `language.rs:100` imports `WasmStore, wasmtime`;
- `language.rs:143` gives **every** parser a `WasmStore` in `with_parser`, which forces
  `WASM_ENGINE` (`language.rs:167-168`, a `LazyLock<wasmtime::Engine>`) on the first parse of
  any file. So today the WASM engine is created at startup even though no WASM grammar
  exists;
- `language_registry.rs:546` `register_wasm_grammars`, `:959-961` loads a `.wasm` grammar
  through the parser's store.

**To make it optional** (what the measurement build did; patch kept out of the commit):
add `wasm-grammars = ["tree-sitter/wasm"]` to `language` (forwarded by `languages`,
`migrator`, `multi_buffer`, `newvim`); drop `features = ["wasm"]` from the four manifests;
`#[cfg(feature = "wasm-grammars")]` the import, the `set_wasm_store` call, `WASM_ENGINE`
and the `.wasm` load branch (which otherwise returns "WASM grammars are not enabled"). About
20 lines. Even with the feature on, attaching the store only when a WASM grammar is
registered would avoid creating the engine for users without one.

**Cost.** Two release builds (`cargo build --release -p newvim`, profile `release`: thin LTO,
1 codegen unit, `debug = "limited"`), same commit, same machine:

| build | binary | stripped | `__TEXT` |
|---|---|---|---|
| as is (tree-sitter `wasm` on) | 132.4 MB | 98.5 MB | 93.0 MB |
| tree-sitter `wasm` off | 123.6 MB | 91.8 MB | 86.7 MB |
| **difference** | **8.8 MB (6.7 %)** | **6.7 MB (6.8 %)** | **6.3 MB** |

Exact bytes: 132,388,824 / 123,564,216 as built, 98,542,104 / 91,837,512 after `strip`.
The second build was the measurement patch above (four manifests, `language.rs`,
`language_registry.rs`), built and then reverted; `cargo tree -p newvim -e normal` showed no
`wasmtime` or `cranelift` crate. `nm` finds 6,655 wasmtime/cranelift symbols in the first
binary and none in the second. Baseline took 10 min 11 s from a cold target directory, the
second 4 min 44 s.

This is the cost of the runtime alone (wasmtime + cranelift through tree-sitter). A full
code-extension host adds `wasmtime-wasi`, wasmtime's component-model support and the
~6,600-line WIT host on top. That part was not measured; expect several more MB.

## 3. `extension_host`

Not vendored. Upstream `U/crates/extension_host/Cargo.toml:18-58`, 39 direct dependencies.

- **Deleted here:** `client` (:23), `cloud_api_types` (:24), `gpui_tokio` (:32),
  `telemetry` (:49).
- **Vendored here:** `collections`, `dap`, `extension`, `fs`, `github_releases`, `gpui`,
  `http_client`, `language`, `lsp`, `node_runtime`, `paths`, `project`, `release_channel`,
  `remote`, `settings`, `task`, `util`, `ztracing`.
- **External, in workspace deps:** `anyhow`, `async-compression`, `async-tar`,
  `async-trait`, `futures`, `log`, `moka`, `semver`, `serde`, `serde_json`,
  `serde_json_lenient`, `tempfile`, `toml`, `tracing`, `url`, `wasmparser`, `wasmtime`,
  `wasmtime-wasi`.

Size of `U/crates/extension_host/src` (14,295 lines):

| part | files | lines |
|---|---|---|
| WASM host | `wasm_host.rs` 1,149, `wasm_host/wit.rs` 1,308, `wit/since_v0_*.rs` 3,982, `capability_granter.rs` 153 | 6,592 |
| store: index, loading, dev extensions, registry client, remote sync | `extension_host.rs` 2,449, `extension_settings.rs` 67 | 2,516 |
| headless/remote | `headless_host.rs` | 809 |
| tests | `extension_store_test.rs` | 4,378 |

The registry/download client is inside `extension_host.rs`, roughly `:661-1040`
(`fetch_extensions` :661, `fetch_extensions_from_api` :813, `install_extension` :851,
`install_latest_extension` :975, `upgrade_extension` :1009). It takes its HTTP client and
telemetry from `client` (`:320-336`).

**A NewVim port** keeps `wasm_host*` and the index/load/unload half of `extension_host.rs`,
and cuts: the registry client (`:661-1040`), auto-install/update (`:746-812`), telemetry
(`:335`), `client`/`cloud_api_types` (replace with a plain `http_client` for the
`download_file` WIT call or deny it), `headless_host.rs` and remote sync, `gpui_tokio`
(only used for the HTTP client). The `wit/since_v0_*` versions can be trimmed to the ones
NewVim chooses to support. Context servers and slash commands belong to the deleted AI
features and their WIT calls can return "unsupported".

**Lazy runtime.** Upstream's `wasmtime::Engine` is a process-global `OnceLock`
(`U/.../wasm_host.rs:556-557`, `Engine::new` :573), created by `WasmHost::new` (:611, :629),
which `ExtensionStore::new` calls (`extension_host.rs:369`, `:397`), so it exists from
startup. For NewVim: run `newvim_extensions::scan` first; construct the store (and so the
engine) only when some extension has `Level::Code`, and only behind a Cargo feature, e.g.
`code-extensions = ["dep:newvim_extension_host", "language/wasm-grammars"]`.

**Recommendation on (c): default-off and deferred.** The runtime by itself costs 6.7 MB
stripped (6.8 % of the binary), and a full host adds more. Today that runtime is in every
build and is created on the first parse, yet nothing here can load a WASM grammar.
Data-only extensions cover themes, icon themes, languages over built-in grammars, snippets,
keymaps and tasks with no runtime. So:
1. Now: put tree-sitter `wasm` behind a `wasm-grammars` feature, off by default (saves
   6.7 MB and the startup engine).
2. Later, when a concrete need appears (most likely language servers from extensions):
   port `extension_host` as `code-extensions`, a feature that turns on `wasm-grammars`, is
   off in the default build, is shipped as a separate build flavour, and is constructed only
   when `scan` finds a `Level::Code` extension.

## 4. Live reload

- **Zed dev extensions** (`U/.../extension_host.rs`): `install_dev_extension` :1119 compiles
  and symlinks the source folder into the installed dir (:1201) then `reload(None)` :1204;
  `rebuild_dev_extension` :1220 recompiles then `reload(Some(id))`. The installed dir is
  watched with `fs.watch` at 100 ms latency (:79, :519); each event sends the extension's
  folder name to a channel (:530). The receiver (:494-497) rebuilds the index
  (`rebuild_extension_index` :1754) and `extensions_updated` :1263 does a sorted merge of old
  and new index: only-old → unload, only-new → load, both and changed or touched → reload
  (:1280-1313).
- **Themes:** `watch_themes` `U/crates/zed/src/main.rs:2423-2454` watches the user themes
  folder and calls `load_user_theme` + `reload_theme` per changed file. It never removes.
- **Snippets:** `SnippetProvider` watches the user snippets folder
  (`crates/snippet_provider/src/lib.rs:189-210`).
- **Languages (debug builds only):** `watch_languages` `U/crates/zed/src/main.rs:2457-2490`
  watches `crates/grammars/src` and calls `LanguageRegistry::reload()` on `.scm` changes.
- **NewVim already** watches config files with `settings::watch_config_file`
  (`crates/settings/src/settings_file.rs:171`) and the `keymaps/` folder with `fs.watch`
  (`crates/newvim/src/config.rs:96-105`).

**Simplest equivalent for a local folder:** one task. `fs.watch(extensions_dir, 100 ms)`,
adding each extension's subfolders to the watcher (non-recursive on Linux, as
`watch_languages` does). On any event batch, run `scan` on the background executor,
`new.changes_since(&old)`, then on the main thread undo `removed` and `changed.0`, apply
`added` and `changed.1`, show `errors` as notifications, and keep `new` as `old`. Scanning a
whole folder of text files per event batch is cheap. It also covers editing, adding,
deleting and renaming. No symlinks and no compile step for data-only extensions.

//! User configuration files: one commented `settings.json`, one `keymap.json`, and a
//! `keymaps/` folder of extra keymap files (imported configs, keymap packs). All of them
//! are watched: saving a file applies it at once, no restart and no scripting language.

use std::{path::Path, sync::Arc};

use editor::{Editor, MultiBuffer};
use fs::Fs;
use futures::StreamExt as _;
use gpui::{
    App, AppContext as _, Context, Global, KeyBinding, TaskExt as _, UpdateGlobal as _, Window,
};
use language::Capability;
use newvim_module::{Keymap, Module};
use settings::{
    BaseKeymap, DEFAULT_KEYMAP_PATH, KeybindSource, KeymapFile, KeymapFileLoadResult,
    Settings as _, SettingsStore, watch_config_file,
};
use util::ResultExt as _;
use workspace::{
    Workspace,
    notifications::{
        NotificationId, show_app_notification, simple_message_notification::MessageNotification,
    },
};

/// The directory of extra keymap files, loaded in name order before `keymap.json`.
pub fn keymaps_dir() -> std::path::PathBuf {
    paths::config_dir().join("keymaps")
}

/// What decides which built-in key bindings are loaded. A reload happens when it changes.
#[derive(PartialEq)]
struct KeymapInputs {
    base: BaseKeymap,
    active_modules: Vec<&'static str>,
}

struct KeymapState {
    modules: &'static [Module],
    inputs: KeymapInputs,
    user_keymap: String,
    /// Keymap files contributed by extensions, loaded after `keymaps/` and before `keymap.json`.
    extension_keymaps: Vec<std::path::PathBuf>,
}

impl Global for KeymapState {}

/// Identifies the one notification about key binding files.
struct KeymapError;

/// Set again after every key binding reload. Modules that cache bindings observe it.
pub struct KeymapsReloaded;

impl Global for KeymapsReloaded {}

/// Load settings and key bindings, create the files on first launch, and keep watching.
pub fn init(fs: Arc<dyn Fs>, modules: &'static [Module], cx: &mut App) {
    let settings_path = paths::settings_file();
    let keymap_path = paths::keymap_file();
    create_if_missing(settings_path, &settings::initial_user_settings_content());
    create_if_missing(keymap_path, &settings::initial_keymap_content());
    std::fs::create_dir_all(keymaps_dir()).log_err();

    // Read once synchronously so the first window already has the user's settings.
    apply_settings(
        &std::fs::read_to_string(settings_path).unwrap_or_default(),
        cx,
    );
    cx.set_global(KeymapState {
        modules,
        inputs: keymap_inputs(modules, cx),
        user_keymap: std::fs::read_to_string(keymap_path).unwrap_or_default(),
        extension_keymaps: Vec::new(),
    });
    reload_keymaps(cx);

    let (mut settings_rx, settings_watcher) =
        watch_config_file(cx.background_executor(), fs.clone(), settings_path.clone());
    cx.spawn(async move |cx| {
        let _watcher = settings_watcher;
        while let Some(content) = settings_rx.next().await {
            cx.update(|cx| {
                apply_settings(&content, cx);
                cx.refresh_windows();
            });
        }
    })
    .detach();

    let (mut keymap_rx, keymap_watcher) =
        watch_config_file(cx.background_executor(), fs.clone(), keymap_path.clone());
    cx.spawn(async move |cx| {
        let _watcher = keymap_watcher;
        while let Some(content) = keymap_rx.next().await {
            cx.update(|cx| {
                // A file that does not parse is not applied: the last good bindings stay.
                if !content.trim().is_empty()
                    && let KeymapFileLoadResult::JsonParseFailure { error } =
                        KeymapFile::load(&content, cx)
                {
                    let id = NotificationId::unique::<KeymapError>();
                    report(id, format!("keymap.json was not applied: {error}"), cx);
                    return;
                }
                cx.global_mut::<KeymapState>().user_keymap = content;
                reload_keymaps(cx);
            });
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let (events, _watcher) = fs
            .watch(&keymaps_dir(), std::time::Duration::from_millis(100))
            .await;
        futures::pin_mut!(events);
        while events.next().await.is_some() {
            cx.update(reload_keymaps);
        }
    })
    .detach();

    // Switching editing style (base keymap, Vim or Helix mode) swaps the built-in bindings.
    cx.observe_global::<SettingsStore>(|cx| {
        let inputs = keymap_inputs(cx.global::<KeymapState>().modules, cx);
        if inputs != cx.global::<KeymapState>().inputs {
            cx.global_mut::<KeymapState>().inputs = inputs;
            reload_keymaps(cx);
        }
    })
    .detach();
}

fn create_if_missing(path: &Path, content: &str) {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).log_err();
        }
        std::fs::write(path, content).log_err();
    }
}

fn keymap_inputs(modules: &'static [Module], cx: &App) -> KeymapInputs {
    KeymapInputs {
        base: *BaseKeymap::get_global(cx),
        active_modules: newvim_module::active_keymaps(modules, cx)
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    }
}

fn apply_settings(content: &str, cx: &mut App) {
    let result = SettingsStore::update_global(cx, |store, cx| store.set_user_settings(content, cx));
    struct SettingsError;
    let id = NotificationId::unique::<SettingsError>();
    match result.parse_status {
        settings::ParseStatus::Failed { error } => {
            log::error!("settings.json: {error}");
            report(id, format!("settings.json was not applied: {error}"), cx);
        }
        _ => workspace::notifications::dismiss_app_notification(&id, cx),
    }
}

/// Replace the keymap files that extensions contribute, and rebind if they changed.
#[cfg(feature = "extensions")]
pub fn set_extension_keymaps(files: Vec<std::path::PathBuf>, cx: &mut App) {
    cx.global_mut::<KeymapState>().extension_keymaps = files;
    reload_keymaps(cx);
}

/// Rebind everything: built-in keymap, base keymap, modules, extra files, then the user's file.
/// Later bindings win, so the user's own file always has the last word.
pub fn reload_keymaps(cx: &mut App) {
    let state = cx.global::<KeymapState>();
    let (modules, user_keymap) = (state.modules, state.user_keymap.clone());
    let extension_keymaps = state.extension_keymaps.clone();
    let mut problems: Vec<String> = Vec::new();

    cx.clear_key_bindings();
    let base = *BaseKeymap::get_global(cx);
    if base != BaseKeymap::None {
        bind_builtin(DEFAULT_KEYMAP_PATH, KeybindSource::Default, cx);
        if let Some(asset) = base.asset_path() {
            bind_builtin(asset, KeybindSource::Base, cx);
        }
    }
    for (name, keymap) in newvim_module::active_keymaps(modules, cx) {
        let source = if name == "vim" {
            KeybindSource::Vim
        } else {
            KeybindSource::Default
        };
        match keymap {
            Keymap::Asset(asset) => bind_builtin(asset, source, cx),
            // A module keymap that does not load is our bug; say so rather than hide it.
            Keymap::Inline(json) => bind_json(json, source, name, &mut problems, cx),
            Keymap::None => {}
        }
    }
    if base != BaseKeymap::None {
        bind_builtin(
            settings::SPECIFIC_OVERRIDES_KEYMAP_PATH,
            KeybindSource::Default,
            cx,
        );
    }

    let mut extra: Vec<_> = std::fs::read_dir(keymaps_dir())
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    extra.sort();
    for path in extra.into_iter().chain(extension_keymaps) {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if let Some(json) = std::fs::read_to_string(&path).log_err() {
            bind_json(&json, KeybindSource::User, &name, &mut problems, cx);
        }
    }
    bind_json(
        &user_keymap,
        KeybindSource::User,
        "keymap.json",
        &mut problems,
        cx,
    );

    cx.set_global(KeymapsReloaded);

    let id = NotificationId::unique::<KeymapError>();
    if problems.is_empty() {
        workspace::notifications::dismiss_app_notification(&id, cx);
    } else {
        report(id, problems.join("\n"), cx);
    }
}

/// Built-in keymaps mention actions of modules this build may not include; skip those.
fn bind_builtin(asset: &str, source: KeybindSource, cx: &mut App) {
    match KeymapFile::load_asset_allow_partial_failure(asset, cx) {
        Ok(bindings) => bind(bindings, source, cx),
        Err(error) => log::error!("{asset}: {error:#}"),
    }
}

fn bind_json(
    json: &str,
    source: KeybindSource,
    name: &str,
    problems: &mut Vec<String>,
    cx: &mut App,
) {
    if json.trim().is_empty() {
        return;
    }
    match KeymapFile::load(json, cx) {
        KeymapFileLoadResult::Success { key_bindings } => bind(key_bindings, source, cx),
        KeymapFileLoadResult::SomeFailedToLoad {
            key_bindings,
            error_message,
        } => {
            bind(key_bindings, source, cx);
            problems.push(format!(
                "{name}: some bindings were skipped.\n{}",
                error_message.0
            ));
        }
        KeymapFileLoadResult::JsonParseFailure { error } => {
            problems.push(format!("{name} was not applied: {error}"));
        }
    }
}

fn bind(mut bindings: Vec<KeyBinding>, source: KeybindSource, cx: &mut App) {
    for binding in &mut bindings {
        binding.set_meta(source.meta());
    }
    cx.bind_keys(bindings);
}

fn report(id: NotificationId, message: String, cx: &mut App) {
    log::error!("{message}");
    show_app_notification(id, cx, move |cx| {
        let message = message.clone();
        cx.new(|cx| MessageNotification::new(message, cx))
    });
}

/// Show `text` in a read-only tab (default settings, default key bindings, import reports).
pub fn open_read_only(
    workspace: &mut Workspace,
    title: &'static str,
    text: String,
    language: &'static str,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let language = workspace.app_state().languages.language_for_name(language);
    let project = workspace.project().clone();
    cx.spawn_in(window, async move |workspace, cx| {
        let language = language.await.log_err();
        let buffer = project
            .update(cx, |project, cx| project.create_buffer(language, false, cx))
            .await?;
        buffer.update(cx, |buffer, cx| {
            buffer.set_text(text, cx);
            buffer.set_capability(Capability::ReadOnly, cx);
        });
        let buffer = cx.new(|cx| MultiBuffer::singleton(buffer, cx).with_title(title.into()));
        workspace.update_in(cx, |workspace, window, cx| {
            let editor = cx.new(|cx| Editor::for_multibuffer(buffer, Some(project), window, cx));
            workspace.add_item_to_active_pane(Box::new(editor), None, true, window, cx);
        })
    })
    .detach_and_log_err(cx);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use theme::Appearance;
    use theme_settings::{ThemeAppearanceMode, ThemeSettings};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "newvim-config-test-{label}-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[gpui::test]
    fn existing_settings_with_one_dark_survive_startup_unchanged(cx: &mut App) {
        let dir = TempDir::new("existing-settings");
        let settings_path = dir.path().join("settings.json");
        let existing_content = concat!(
            "// Existing dev-build settings\n",
            "{\n",
            "  \"base_keymap\": \"Emacs\",\n",
            "  \"vim_mode\": true,\n",
            "  \"buffer_font_size\": 14,\n",
            "  // Keep the saved dark theme choice\n",
            "  \"theme\": {\n",
            "    \"mode\": \"system\",\n",
            "    \"light\": \"One Light\",\n",
            "    \"dark\": \"One Dark\",\n",
            "  },\n",
            "}\n",
        );
        std::fs::write(&settings_path, existing_content).expect("write existing settings");

        create_if_missing(&settings_path, &settings::initial_user_settings_content());

        let on_disk = std::fs::read(&settings_path).expect("read settings.json after startup");
        assert_eq!(
            on_disk,
            existing_content.as_bytes(),
            "first-launch file creation must not overwrite an existing settings.json"
        );

        let loaded_text =
            std::fs::read_to_string(&settings_path).expect("read settings.json as UTF-8");
        let mut store = SettingsStore::new(cx, &settings::default_settings());
        store
            .set_user_settings(&loaded_text, cx)
            .expect("existing settings.json should parse cleanly");

        assert_eq!(*store.get::<BaseKeymap>(None), BaseKeymap::Emacs);

        let theme_settings = store.get::<ThemeSettings>(None);
        assert_eq!(
            theme_settings.theme.mode(),
            Some(ThemeAppearanceMode::System)
        );
        assert_eq!(
            theme_settings.theme.name(Appearance::Dark).0.as_ref(),
            "One Dark"
        );
        assert_eq!(
            theme_settings.theme.name(Appearance::Light).0.as_ref(),
            "One Light"
        );
    }

    #[gpui::test]
    fn missing_settings_creates_template_with_newvim_arcade_dark_theme(cx: &mut App) {
        let dir = TempDir::new("missing-settings");
        let settings_path = dir.path().join("nested").join("settings.json");
        assert!(!settings_path.exists());

        let initial_content = settings::initial_user_settings_content();
        create_if_missing(&settings_path, &initial_content);

        let on_disk = std::fs::read(&settings_path).expect("read created settings.json");
        assert_eq!(
            on_disk,
            initial_content.as_bytes(),
            "first-launch file creation should write the initial user settings template"
        );

        let loaded_text =
            std::fs::read_to_string(&settings_path).expect("read created settings.json as UTF-8");
        let mut store = SettingsStore::new(cx, &settings::default_settings());
        store
            .set_user_settings(&loaded_text, cx)
            .expect("created settings.json should parse cleanly");

        let theme_settings = store.get::<ThemeSettings>(None);
        assert_eq!(
            theme_settings.theme.mode(),
            Some(ThemeAppearanceMode::System)
        );
        assert_eq!(
            theme_settings.theme.name(Appearance::Dark).0.as_ref(),
            "NewVim Arcade"
        );
        assert_eq!(
            theme_settings.theme.name(Appearance::Light).0.as_ref(),
            "NewVim Arcade Light"
        );
    }
}

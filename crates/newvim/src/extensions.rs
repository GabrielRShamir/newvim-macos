//! Data-only extensions: a folder of folders, each with themes, icon themes, languages,
//! snippets and keymaps as plain files. `newvim_extensions` finds them; this file hands
//! their contents to the editor's registries and takes them back out when a folder
//! changes or disappears, so editing an extension is live: save the file, see the result.
//!
//! Code extensions (WASM) are recognised but not loaded by this build (docs/adr/0004).

use std::{path::PathBuf, sync::Arc};

use collections::HashMap;
use fs::Fs;
use futures::{FutureExt as _, StreamExt as _};
use gpui::{
    App, AppContext as _, DismissEvent, EventEmitter, FocusHandle, Focusable, Global, SharedString,
    actions,
};
use language::{
    LanguageConfig, LanguageName, LanguageQueries, LanguageRegistration, LanguageRegistry,
    LoadedLanguage, QueryFileContents, QueryFiles,
};
use newvim_extensions::{Extension, Level, Scan};
use snippet_provider::SnippetRegistry;
use theme::ThemeRegistry;
use ui::prelude::*;
use util::ResultExt as _;
use workspace::notifications::{
    NotificationId, dismiss_app_notification, show_app_notification,
    simple_message_notification::MessageNotification,
};
use workspace::{ModalView, Workspace};

/// Where extensions live. A folder here needs no publishing and no install step.
pub fn extensions_dir() -> PathBuf {
    paths::config_dir().join("extensions")
}

/// What one extension put into the registries, so it can be taken out again.
#[derive(Default)]
struct Applied {
    themes: Vec<SharedString>,
    icon_themes: Vec<SharedString>,
    languages: Vec<LanguageName>,
    snippets: Vec<PathBuf>,
}

struct Loaded {
    languages: Arc<LanguageRegistry>,
    scan: Scan,
    applied: HashMap<String, Applied>,
}

impl Global for Loaded {}

actions!(
    newvim,
    [
        /// Lists installed extensions and installs data extensions from a local folder.
        OpenExtensions
    ]
);

fn init_ui(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &OpenExtensions, window, cx| {
            workspace.toggle_modal(window, cx, |_, cx| {
                cx.observe_global::<Loaded>(|_, cx| cx.notify()).detach();
                ExtensionsModal {
                    focus_handle: cx.focus_handle(),
                    installing: false,
                    status: None,
                }
            });
        });
    })
    .detach();
}

struct ExtensionsModal {
    focus_handle: FocusHandle,
    installing: bool,
    status: Option<(String, Color)>,
}

impl EventEmitter<DismissEvent> for ExtensionsModal {}

impl ModalView for ExtensionsModal {}

impl Focusable for ExtensionsModal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ExtensionsModal {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    fn browse(&mut self, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        self.installing = true;
        self.status = None;
        cx.notify();
        let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Install Extension".into()),
        });
        cx.spawn(async move |modal, cx| {
            let result = async {
                let Some(source) = chosen.await??.and_then(|paths| paths.into_iter().next()) else {
                    return anyhow::Ok(None);
                };
                let id = cx
                    .background_spawn(async move {
                        newvim_extensions::install(&source, &extensions_dir())
                    })
                    .await?;
                cx.update(rescan);
                Ok(Some(id))
            }
            .await;
            modal
                .update(cx, |modal, cx| {
                    modal.installing = false;
                    modal.status = match result {
                        Ok(Some(id)) => Some((format!("Installed {id}"), Color::Success)),
                        Ok(None) => None,
                        Err(error) => Some((
                            format!("Could not install extension. {error:#}"),
                            Color::Error,
                        )),
                    };
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }
}

impl Render for ExtensionsModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scan = &cx.global::<Loaded>().scan;
        let list = v_flex()
            .id("installed-extensions")
            .max_h(window.viewport_size().height * 0.5)
            .overflow_y_scroll()
            .gap_2()
            .when(
                scan.extensions.is_empty() && scan.errors.is_empty(),
                |list| list.child(Label::new("No extensions installed").color(Color::Muted)),
            )
            .children(scan.extensions.iter().map(|extension| {
                let kind = match extension.level {
                    Level::Data => "Data extension".into(),
                    Level::Code(reason) => format!("Code support unavailable ({reason})"),
                };
                v_flex().child(Label::new(extension.name.clone())).child(
                    Label::new(format!("{} · {} · {kind}", extension.id, extension.version))
                        .color(Color::Muted),
                )
            }))
            .children(scan.errors.iter().map(|error| {
                div()
                    .text_color(cx.theme().status().error)
                    .child(error.to_string())
            }));

        let modal = v_flex()
            .key_context("LocalExtensions")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|_, _: &menu::Cancel, _, cx| cx.emit(DismissEvent)))
            .elevation_3(cx)
            .w(rems(36.))
            .max_w(window.viewport_size().width * 0.9)
            .p_3()
            .gap_3()
            .child(Headline::new("Installed Extensions").size(HeadlineSize::Small))
            .child(list)
            .when_some(self.status.as_ref(), |modal, (message, color)| {
                modal.child(div().text_color(color.color(cx)).child(message.clone()))
            });
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let modal = modal
            .on_action(cx.listener(|this, _: &menu::Confirm, _, cx| this.browse(cx)))
            .child(
                h_flex().justify_end().child(
                    Button::new(
                        "install-local-extension",
                        if self.installing {
                            "Installing…"
                        } else {
                            "Install from Folder…"
                        },
                    )
                    .disabled(self.installing)
                    .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                ),
            );
        modal
    }
}

pub fn init(languages: Arc<LanguageRegistry>, fs: Arc<dyn Fs>, cx: &mut App) {
    init_ui(cx);
    std::fs::create_dir_all(extensions_dir()).log_err();
    cx.set_global(Loaded {
        languages,
        scan: Scan::default(),
        applied: HashMap::default(),
    });
    rescan(cx);

    cx.spawn(async move |cx| {
        let (events, _watcher) = fs
            .watch(&extensions_dir(), std::time::Duration::from_millis(200))
            .await;
        futures::pin_mut!(events);
        while events.next().await.is_some() {
            cx.update(rescan);
        }
    })
    .detach();
}

/// Bring the registries in line with what is on disk now.
// shortcut: reads extension files on the main thread. They are small text files read on
// startup and on save; move to a background task if an extension ever ships something big.
fn rescan(cx: &mut App) {
    let Some(scan) = newvim_extensions::scan(&extensions_dir()).log_err() else {
        return;
    };
    let previous = std::mem::take(&mut cx.global_mut::<Loaded>().scan);
    let changes = scan.changes_since(&previous);
    let unload: Vec<String> = changes
        .removed
        .iter()
        .map(|extension| extension.id.clone())
        .chain(changes.changed.iter().map(|(old, _)| old.id.clone()))
        .collect();
    let load: Vec<Extension> = changes
        .added
        .iter()
        .map(|extension| (*extension).clone())
        .chain(changes.changed.iter().map(|(_, new)| (*new).clone()))
        .collect();
    drop(changes);

    let mut problems: Vec<String> = scan.errors.iter().map(|error| error.to_string()).collect();
    for id in unload {
        if let Some(applied) = cx.global_mut::<Loaded>().applied.remove(&id) {
            unapply(applied, cx);
        }
    }
    for extension in &load {
        let applied = apply(extension, &mut problems, cx);
        cx.global_mut::<Loaded>()
            .applied
            .insert(extension.id.clone(), applied);
    }
    for extension in &scan.extensions {
        if let Level::Code(needs) = extension.level {
            problems.push(format!(
                "{}: its files were loaded, but `{needs}` needs code extensions, which this build does not include",
                extension.id
            ));
        }
    }

    let keymaps = scan
        .extensions
        .iter()
        .flat_map(|extension| extension.files.keymaps.clone())
        .collect();
    cx.global_mut::<Loaded>().scan = scan;
    theme_settings::reload_theme(cx);
    theme_settings::reload_icon_theme(cx);
    crate::config::set_extension_keymaps(keymaps, cx);

    struct ExtensionProblems;
    let id = NotificationId::unique::<ExtensionProblems>();
    if problems.is_empty() {
        dismiss_app_notification(&id, cx);
    } else {
        let message = format!("Extensions:\n{}", problems.join("\n"));
        log::warn!("{message}");
        show_app_notification(id, cx, move |cx| {
            let message = message.clone();
            cx.new(|cx| MessageNotification::new(message, cx))
        });
    }
}

fn apply(extension: &Extension, problems: &mut Vec<String>, cx: &mut App) -> Applied {
    let mut applied = Applied::default();
    let themes = ThemeRegistry::global(cx);
    let mut fail = |what: &std::path::Path, error: anyhow::Error| {
        problems.push(format!("{}: {}: {error:#}", extension.id, what.display()));
    };

    for path in &extension.files.themes {
        let result = (|| {
            let bytes = std::fs::read(path)?;
            let names: Vec<SharedString> = theme_settings::deserialize_user_theme(&bytes)?
                .themes
                .into_iter()
                .map(|theme| theme.name.into())
                .collect();
            // Unloading removes themes by name, which would take a built-in theme with it.
            let taken = themes.list_names();
            if let Some(name) = names.iter().find(|name| taken.contains(name)) {
                anyhow::bail!("a theme named \"{name}\" already exists");
            }
            theme_settings::load_user_theme(&themes, &bytes)?;
            anyhow::Ok(names)
        })();
        match result {
            Ok(names) => applied.themes.extend(names),
            Err(error) => fail(path, error),
        }
    }

    for path in &extension.files.icon_themes {
        let result = (|| {
            let bytes = std::fs::read(path)?;
            let names: Vec<SharedString> = theme::deserialize_icon_theme(&bytes)?
                .themes
                .into_iter()
                .map(|theme| theme.name.into())
                .collect();
            // As for themes: unloading removes by name, and the built-in icon theme is the
            // fallback the app cannot run without.
            let taken = themes.list_icon_themes();
            if let Some(name) = names
                .iter()
                .find(|name| taken.iter().any(|meta| meta.name == **name))
            {
                anyhow::bail!("an icon theme named \"{name}\" already exists");
            }
            themes.load_icon_theme(path, &extension.dir, bytes)?;
            anyhow::Ok(names)
        })();
        match result {
            Ok(names) => applied.icon_themes.extend(names),
            Err(error) => fail(path, error),
        }
    }

    let mut registrations = Vec::new();
    for dir in &extension.files.languages {
        match load_language(dir) {
            Ok(loaded) => {
                applied.languages.push(loaded.config.name.clone());
                let dir = dir.clone();
                registrations.push(LanguageRegistration {
                    name: loaded.config.name.clone(),
                    grammar_name: loaded.config.grammar.clone(),
                    matcher: loaded.config.matcher.clone(),
                    hidden: loaded.config.hidden,
                    // Read again when the language is first used: the registry keeps the loader.
                    load: Arc::new(move || {
                        let dir = dir.clone();
                        async move { load_language(&dir) }.boxed()
                    }),
                });
            }
            Err(error) => fail(dir, error),
        }
    }
    if !registrations.is_empty() {
        cx.global::<Loaded>()
            .languages
            .update_extension_languages(&[], &[], registrations);
    }

    let snippets = SnippetRegistry::global(cx);
    for path in &extension.files.snippets {
        let result = std::fs::read_to_string(path)
            .map_err(anyhow::Error::from)
            .and_then(|contents| snippets.register_snippets(path, &contents));
        match result {
            Ok(()) => applied.snippets.push(path.clone()),
            Err(error) => fail(path, error),
        }
    }

    if let Some(tasks) = &extension.files.tasks {
        fail(
            tasks,
            anyhow::anyhow!(
                "extension-wide tasks are not supported yet; put tasks.json inside a language folder"
            ),
        );
    }
    applied
}

fn unapply(applied: Applied, cx: &mut App) {
    let themes = ThemeRegistry::global(cx);
    themes.remove_user_themes(&applied.themes);
    themes.remove_icon_themes(&applied.icon_themes);
    cx.global::<Loaded>()
        .languages
        .remove_languages(&applied.languages, &[]);
    let snippets = SnippetRegistry::global(cx);
    for path in applied.snippets {
        // The registry has no "remove"; an empty file for the same path clears it.
        snippets.register_snippets(&path, "{}").log_err();
    }
}

/// A language folder: `config.toml`, the `*.scm` query files it has, and optional `tasks.json`.
fn load_language(dir: &std::path::Path) -> anyhow::Result<LoadedLanguage> {
    let config = LanguageConfig::from_toml(&std::fs::read_to_string(
        dir.join(LanguageConfig::FILE_NAME),
    )?)?;
    let queries =
        LanguageQueries::from_files(QueryFiles::all().query_files().filter_map(|query| {
            let contents = std::fs::read_to_string(dir.join(query.file_name())).ok()?;
            Some(QueryFileContents::new(query, contents.into()))
        }));
    let context_provider = std::fs::read_to_string(dir.join("tasks.json"))
        .ok()
        .and_then(|contents| {
            let templates = settings::parse_json_with_comments(&contents).log_err()?;
            Some(Arc::new(project::ContextProviderWithTasks::new(templates)) as Arc<_>)
        });
    Ok(LoadedLanguage {
        config,
        queries,
        context_provider,
        toolchain_provider: None,
        manifest_name: None,
    })
}

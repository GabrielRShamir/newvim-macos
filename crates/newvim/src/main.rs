//! NewVim: a plain text editor built from Zed's editor crates.
//! No AI, no collaboration, no telemetry, no sign-in. The only HTTP client linked in is
//! `BlockedHttpClient`, which refuses every request (see docs/adr/0002).
//!
//! This file wires the core together. Features live in modules (`modules.rs`).

mod config;
#[cfg(feature = "extensions")]
mod extensions;
mod home;
#[cfg(feature = "import")]
mod import;
mod menus;
mod mode_pill;
mod modules;
mod startup;

use std::{path::PathBuf, sync::Arc};

use db::{AppDatabase, kvp::KeyValueStore};
use fs::{Fs, RealFs};
use futures::StreamExt as _;
use gpui::{
    App, AppContext as _, TaskExt as _, TitlebarOptions, WindowOptions, actions, point, px,
};
use http_client::{BlockedHttpClient, HttpClientWithUrl};
use language::LanguageRegistry;
use node_runtime::NodeRuntime;
use session::{AppSession, Session};
use util::ResultExt as _;
use workspace::{AppState, OpenOptions, Workspace};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Opens the settings window at a `newvim://settings/<key>` link's key.
fn open_setting(path: String) -> Box<dyn gpui::Action> {
    Box::new(zed_actions::OpenSettingsAt { path, target: None })
}

actions!(
    newvim,
    [
        /// Shows every setting with its default value.
        #[action(deprecated_aliases = ["zed::OpenDefaultSettings"])]
        OpenDefaultSettings,
        /// Translates a Vim, Neovim or Emacs config file into settings and key bindings.
        ImportConfig,
    ]
);

fn main() {
    // `util::shell_env` re-runs this binary with `--printenv` to capture the login shell's env.
    if std::env::args().nth(1).as_deref() == Some("--printenv") {
        util::shell_env::print_env();
        return;
    }
    zlog::init();
    zlog::init_output_stdout();

    // `--user-data-dir DIR` keeps settings, key bindings and state under DIR: a portable
    // install, or a throwaway profile for testing.
    let mut args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if let Some(flag) = args.iter().position(|arg| arg == "--user-data-dir")
        && flag + 1 < args.len()
    {
        paths::set_custom_data_dir(&args[flag + 1].to_string_lossy());
        args.drain(flag..=flag + 1);
    }
    // `--action NAME` runs a command once the window is open, e.g.
    // `newvim --action newvim::KeyPlayground`. May be given more than once.
    let mut startup_actions = Vec::new();
    while let Some(flag) = args.iter().position(|arg| arg == "--action")
        && flag + 1 < args.len()
    {
        startup_actions.push(args[flag + 1].to_string_lossy().into_owned());
        args.drain(flag..=flag + 1);
    }

    // `newvim import FILE` translates another editor's config without opening a window.
    #[cfg(feature = "import")]
    if args.first().is_some_and(|arg| arg == "import") {
        std::process::exit(import::run_cli(&args[1..]).into());
    }

    // `newvim ext new|list|path` manages the local extensions folder.
    #[cfg(feature = "extensions")]
    if args.first().is_some_and(|arg| arg == "ext") {
        let args: Vec<String> = args[1..]
            .iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let code = newvim_extensions::run_cli(
            &args,
            &extensions::extensions_dir(),
            &mut std::io::stdout(),
        );
        std::process::exit(code);
    }

    // After `--user-data-dir`: the log path follows it.
    init_file_logging(paths::logs_dir(), paths::log_file(), paths::old_log_file());

    let app = gpui_platform::application().with_assets(assets::Assets);
    // Finder hands files over as URLs: those it launched us with arrive before `run`.
    let (finder_urls, mut finder_rx) = futures::channel::mpsc::unbounded();
    app.on_open_urls(move |urls| {
        finder_urls.unbounded_send(urls).ok();
    });
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            startup::new_window(cx);
        }
    });
    let app_db = AppDatabase::new();
    let session = app.background_executor().spawn(Session::new(
        uuid::Uuid::new_v4().to_string(),
        KeyValueStore::from_app_db(&app_db),
    ));
    let fs = RealFs::new(None, app.background_executor());
    // A path that does not exist yet is a new file: keep its name, made absolute. A missing
    // name that looks like an option (`--verbose`) is dropped rather than opened as a file.
    let mut paths: Vec<PathBuf> = args
        .into_iter()
        .filter_map(|p| match std::fs::canonicalize(&p) {
            Ok(path) => Some(path),
            Err(_) if p.to_string_lossy().starts_with('-') => None,
            Err(_) => std::path::absolute(&p).ok(),
        })
        .collect();

    app.run(move |cx| {
        cx.set_global(app_db);
        menu::init();
        zed_actions::init();
        release_channel::init(semver::Version::parse(APP_VERSION).unwrap(), cx);
        settings::init(cx);
        follow_reduce_motion_setting(cx);
        zlog_settings::init(cx);
        <dyn Fs>::set_global(fs.clone(), cx);
        load_embedded_fonts(cx);

        // gpui and the language-server adapters ask the app for an HTTP client; ours refuses.
        cx.set_http_client(Arc::new(HttpClientWithUrl::new(
            Arc::new(BlockedHttpClient),
            "http://localhost",
            None,
        )));

        let languages = Arc::new(LanguageRegistry::new(cx.background_executor().clone()));
        let node_runtime = NodeRuntime::unavailable();
        languages::init(languages.clone(), fs.clone(), node_runtime.clone(), cx);

        let session = cx.foreground_executor().block_on(session);
        let app_state = Arc::new(AppState {
            languages,
            fs: fs.clone(),
            build_window_options,
            node_runtime,
            session: cx.new(|cx| AppSession::new(session, cx)),
        });
        AppState::set_global(app_state.clone(), cx);

        project::Project::init(cx);
        json_schema_store::init(cx);
        theme_settings::init(theme::LoadThemes::All(Box::new(assets::Assets)), cx);
        // Syntax colors come from the theme; hand it to the languages now and on change.
        app_state
            .languages
            .set_theme(theme::ActiveTheme::theme(cx).clone());
        cx.observe_global::<theme::GlobalTheme>({
            let languages = app_state.languages.clone();
            move |cx| languages.set_theme(theme::ActiveTheme::theme(cx).clone())
        })
        .detach();
        snippet_provider::init(cx);
        editor::init(cx);
        workspace::init(app_state.clone(), cx);
        search::init(cx);
        go_to_line::init(cx);
        file_finder::init(cx);
        command_palette::init(cx);
        for module in modules::MODULES {
            (module.init)(cx);
        }

        // After every action is registered, so key bindings can refer to all of them.
        config::init(fs.clone(), modules::MODULES, cx);
        #[cfg(feature = "extensions")]
        extensions::init(app_state.languages.clone(), fs.clone(), cx);
        menus::init(APP_VERSION, cx);
        register_file_actions(cx);
        home::init(cx);
        cx.on_action(|_: &workspace::NewWindow, cx| startup::new_window(cx));
        cx.observe_new(|workspace: &mut Workspace, window, cx| {
            let Some(window) = window else { return };
            let cursor_position =
                cx.new(|_| go_to_line::cursor_position::CursorPosition::new(workspace));
            let mode_pill = cx.new(|cx| mode_pill::ModePill::new(workspace, cx));
            workspace.status_bar().update(cx, |status_bar, cx| {
                status_bar.add_left_item(mode_pill, window, cx);
                status_bar.add_right_item(cursor_position, window, cx);
            });
        })
        .detach();

        let mut setting_links = Vec::new();
        while let Ok(urls) = finder_rx.try_recv() {
            setting_links.extend(startup::setting_links(&urls));
            paths.extend(startup::file_paths(urls));
        }
        let open = startup::open(paths, app_state.clone(), cx);
        cx.spawn(async move |cx| {
            while let Some(urls) = finder_rx.next().await {
                for path in startup::setting_links(&urls) {
                    cx.update(|cx| {
                        let window = cx.active_window().or_else(|| cx.windows().first().copied());
                        window.map(|window| {
                            window.update(cx, |_, window, cx| {
                                window.dispatch_action(open_setting(path), cx)
                            })
                        })
                    });
                }
                let paths = startup::file_paths(urls);
                if paths.is_empty() {
                    continue;
                }
                let app_state = app_state.clone();
                cx.update(|cx| {
                    workspace::open_paths(&paths, app_state, OpenOptions::default(), cx)
                })
                .await
                .log_err();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            if let Err(e) = open.await {
                log::error!("failed to open window: {e:#}");
            }
            // No window is "active" when the app was started in the background.
            let Some(window) =
                cx.update(|cx| cx.active_window().or_else(|| cx.windows().first().copied()))
            else {
                return;
            };
            let actions = startup_actions
                .into_iter()
                .filter_map(|name| {
                    cx.update(|cx| cx.build_action(&name, None))
                        .inspect_err(|error| log::error!("--action {name}: {error}"))
                        .ok()
                })
                .chain(setting_links.into_iter().map(open_setting))
                .collect::<Vec<_>>();
            for action in actions {
                // An action is routed through the focused element of the last drawn frame,
                // so wait (at most 2 s) until a frame that can route it has been drawn.
                for _ in 0..40 {
                    let ready = window
                        .update(cx, |_, window, cx| window.is_action_available(&*action, cx))
                        .unwrap_or(true);
                    if ready {
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(50))
                        .await;
                }
                window
                    .update(cx, |_, window, cx| window.dispatch_action(action, cx))
                    .ok();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Actions that open the configuration files themselves, for people who prefer text.
fn register_file_actions(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace
            .register_action(|workspace, _: &zed_actions::OpenSettingsFile, window, cx| {
                let path = paths::settings_file().clone();
                workspace
                    .open_abs_path(path, OpenOptions::default(), window, cx)
                    .detach_and_log_err(cx);
            })
            .register_action(|workspace, _: &zed_actions::OpenKeymapFile, window, cx| {
                let path = paths::keymap_file().clone();
                workspace
                    .open_abs_path(path, OpenOptions::default(), window, cx)
                    .detach_and_log_err(cx);
            })
            .register_action(|workspace, _: &OpenDefaultSettings, window, cx| {
                let text = settings::default_settings().into_owned();
                config::open_read_only(workspace, "Default Settings", text, "JSONC", window, cx);
            })
            .register_action(|_, _: &ImportConfig, window, cx| {
                #[cfg(feature = "import")]
                import_config(window, cx);
                #[cfg(not(feature = "import"))]
                let _ = (window, cx);
            })
            .register_action(
                |workspace, _: &zed_actions::OpenDefaultKeymap, window, cx| {
                    let text = settings::default_keymap().into_owned();
                    config::open_read_only(
                        workspace,
                        "Default Key Bindings",
                        text,
                        "JSONC",
                        window,
                        cx,
                    );
                },
            );
    })
    .detach();
}

/// Ask for a config file, import it, and show what was and was not translated.
#[cfg(feature = "import")]
fn import_config(window: &mut gpui::Window, cx: &mut gpui::Context<Workspace>) {
    let chosen = cx.prompt_for_paths(gpui::PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some("Import".into()),
    });
    cx.spawn_in(window, async move |workspace, cx| {
        let Some(source) = chosen.await??.and_then(|paths| paths.into_iter().next()) else {
            return anyhow::Ok(());
        };
        let settings_file = paths::settings_file().clone();
        let report = cx
            .background_spawn({
                let (source, settings_file) = (source.clone(), settings_file.clone());
                async move { import::import_file(&source, &settings_file, &config::keymaps_dir()) }
            })
            .await
            .map(|applied| applied.report(&source, &settings_file))
            .unwrap_or_else(|error| format!("Nothing was imported.\n\n{error:#}\n"));
        workspace.update_in(cx, |workspace, window, cx| {
            config::open_read_only(workspace, "Import Report", report, "Plain Text", window, cx);
        })
    })
    .detach_and_log_err(cx);
}

/// Logs to a file as well as stdout (Finder launches have no terminal), and writes a panic to
/// that file before the default hook runs, so a crash leaves evidence. Rotated at 1 MB.
fn init_file_logging(dir: &std::path::Path, log: &'static PathBuf, old_log: &'static PathBuf) {
    if let Err(err) =
        std::fs::create_dir_all(dir).and_then(|()| zlog::init_output_file(log, Some(old_log)))
    {
        log::error!("cannot write the log file {}: {err}", log.display());
        return;
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!(
            "panic: {info}\n{}",
            std::backtrace::Backtrace::force_capture()
        );
        zlog::flush();
        default_hook(info);
    }));
}

/// Applies `reduce_motion`; the default, `system`, follows macOS Reduce Motion as it changes.
fn follow_reduce_motion_setting(cx: &mut App) {
    use gpui::ReadGlobal as _;
    fn apply(cx: &mut App) {
        let mode = settings::SettingsStore::global(cx)
            .merged_settings()
            .reduce_motion
            .unwrap_or_default();
        match mode {
            settings::ReduceMotionMode::System => cx.follow_system_reduce_motion(),
            settings::ReduceMotionMode::On => cx.set_reduce_motion(true),
            settings::ReduceMotionMode::Off => cx.set_reduce_motion(false),
        }
    }
    apply(cx);
    cx.observe_global::<settings::SettingsStore>(apply).detach();
}

fn load_embedded_fonts(cx: &App) {
    let assets = cx.asset_source();
    let fonts = assets
        .list("fonts")
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.ends_with(".ttf"))
        .filter_map(|p| assets.load(&p).ok().flatten())
        .collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        log::error!("failed to load embedded fonts: {e:#}");
    }
}

fn build_window_options(_display: Option<uuid::Uuid>, _cx: &mut App) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("NewVim".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(9.0), px(9.0))),
        }),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, UpdateGlobal as _};
    use settings::{ReduceMotionMode, SettingsStore};

    #[test]
    fn a_panic_is_written_to_the_log_file() {
        let dir = std::env::temp_dir().join(format!("newvim-log-test-{}", std::process::id()));
        let log: &'static std::path::PathBuf = Box::leak(Box::new(dir.join("NewVim.log")));
        let old_log: &'static std::path::PathBuf = Box::leak(Box::new(dir.join("NewVim.log.old")));
        zlog::try_init(None).ok();
        super::init_file_logging(&dir, log, old_log);

        std::panic::catch_unwind(|| panic!("probe panic")).ok();

        let text = std::fs::read_to_string(log).unwrap();
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            text.contains("panic: panicked at") && text.contains("probe panic"),
            "{text}"
        );
    }

    #[gpui::test]
    fn reduce_motion_follows_the_system_until_set(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = SettingsStore::test(cx);
            cx.set_global(store);
            super::follow_reduce_motion_setting(cx);
        });
        let reduce_motion = |cx: &mut TestAppContext| cx.update(|cx| cx.reduce_motion());

        cx.simulate_system_reduce_motion(true);
        assert!(reduce_motion(cx), "the default follows the system");
        cx.simulate_system_reduce_motion(false);
        assert!(!reduce_motion(cx));

        cx.update(|cx| {
            SettingsStore::update_global(cx, |store, cx| {
                store.update_user_settings(cx, |s| s.reduce_motion = Some(ReduceMotionMode::On))
            })
        });
        assert!(reduce_motion(cx), "\"on\" ignores the system");
    }
}

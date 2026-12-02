//! NewVim: a plain text editor built from Zed's editor crates.
//! No AI, no collaboration, no telemetry, no network: the client is wired to a blocked HTTP client
//! and never connects. It only exists because `workspace`/`project` still require one.

use std::{path::PathBuf, sync::Arc};

use client::{Client, UserStore};
use db::{AppDatabase, kvp::KeyValueStore};
use fs::{Fs, RealFs};
use gpui::{App, AppContext as _, Menu, MenuItem, TitlebarOptions, WindowOptions, point, px};
use http_client::{BlockedHttpClient, HttpClientWithUrl};
use language::LanguageRegistry;
use node_runtime::NodeRuntime;
use session::{AppSession, Session};
use settings::KeymapFile;
use workspace::{AppState, OpenOptions, WorkspaceStore};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    // `util::shell_env` re-runs this binary with `--printenv` to capture the login shell's env.
    if std::env::args().nth(1).as_deref() == Some("--printenv") {
        util::shell_env::print_env();
        return;
    }
    zlog::init();
    zlog::init_output_stdout();

    let app = gpui_platform::application().with_assets(assets::Assets);
    let app_db = AppDatabase::new();
    let session = app.background_executor().spawn(Session::new(
        uuid::Uuid::new_v4().to_string(),
        KeyValueStore::from_app_db(&app_db),
    ));
    let fs = RealFs::new(None, app.background_executor());
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .filter_map(|p| std::fs::canonicalize(p).ok())
        .collect();

    app.run(move |cx| {
        cx.set_global(app_db);
        menu::init();
        zed_actions::init();
        release_channel::init(semver::Version::parse(APP_VERSION).unwrap(), cx);
        gpui_tokio::init(cx);
        settings::init(cx);
        zlog_settings::init(cx);
        <dyn Fs>::set_global(fs.clone(), cx);
        load_embedded_fonts(cx);

        // shortcut: offline Client so project/workspace compile unchanged; remove once they no longer need it.
        let http = Arc::new(HttpClientWithUrl::new(
            Arc::new(BlockedHttpClient),
            "http://localhost",
            None,
        ));
        cx.set_http_client(http.clone());
        let client = Client::new(Arc::new(clock::RealSystemClock), http, cx);

        let languages = Arc::new(LanguageRegistry::new(cx.background_executor().clone()));
        let node_runtime = NodeRuntime::unavailable();
        languages::init(languages.clone(), fs.clone(), node_runtime.clone(), cx);

        let user_store = cx.new(|cx| UserStore::new(client.clone(), cx));
        let workspace_store = cx.new(|cx| WorkspaceStore::new(client.clone(), cx));
        let session = cx.foreground_executor().block_on(session);
        let app_state = Arc::new(AppState {
            languages,
            client: client.clone(),
            user_store,
            workspace_store,
            fs: fs.clone(),
            build_window_options,
            node_runtime,
            session: cx.new(|cx| AppSession::new(session, cx)),
        });
        AppState::set_global(app_state.clone(), cx);

        project::Project::init(&client, cx);
        theme_settings::init(theme::LoadThemes::All(Box::new(assets::Assets)), cx);
        editor::init(cx);
        workspace::init(app_state.clone(), cx);
        search::init(cx);
        go_to_line::init(cx);
        file_finder::init(cx);
        command_palette::init(cx);

        load_keymap(cx);
        cx.on_action(|_: &zed_actions::Quit, cx| cx.quit());
        cx.set_menus(vec![
            Menu::new("NewVim").items([MenuItem::action("Quit NewVim", zed_actions::Quit)]),
        ]);

        let open = if paths.is_empty() {
            workspace::open_new(
                OpenOptions::default(),
                app_state,
                cx,
                |workspace, window, cx| {
                    editor::Editor::new_file(workspace, &Default::default(), window, cx);
                },
            )
        } else {
            let task = workspace::open_paths(&paths, app_state, OpenOptions::default(), cx);
            cx.background_executor()
                .spawn(async move { task.await.map(|_| ()) })
        };
        cx.spawn(async move |_| {
            if let Err(e) = open.await {
                log::error!("failed to open window: {e:#}");
            }
        })
        .detach();
        cx.activate(true);
    });
}

fn load_keymap(cx: &mut App) {
    // Zed's default keymap references actions from crates we don't ship; skip those bindings.
    match KeymapFile::load_asset_allow_partial_failure(settings::DEFAULT_KEYMAP_PATH, cx) {
        Ok(bindings) => cx.bind_keys(bindings),
        Err(e) => log::error!("failed to load default keymap: {e:#}"),
    }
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

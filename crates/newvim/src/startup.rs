//! What a launch opens: the paths it was given (on the command line or by Finder), else
//! the last session as `restore_on_startup` asks, else an empty window, which shows the
//! start page (`home.rs`).

use std::{path::PathBuf, sync::Arc};

use gpui::{App, AsyncApp, Task, TaskExt as _};
use settings::{OnNewWindow, Settings as _};
use workspace::{
    AppState, OpenOptions, RestoreOnStartupBehavior, SerializedWorkspaceLocation, SessionWorkspace,
    WorkspaceDb, WorkspaceSettings,
};

/// Opens `paths`, or, given none, the last session; a window is open when it finishes.
pub fn open(
    paths: Vec<PathBuf>,
    app_state: Arc<AppState>,
    cx: &mut App,
) -> Task<anyhow::Result<()>> {
    if !paths.is_empty() {
        let task = workspace::open_paths(&paths, app_state, OpenOptions::default(), cx);
        return cx
            .background_executor()
            .spawn(async move { task.await.map(|_| ()) });
    }
    let behavior = WorkspaceSettings::get_global(cx).restore_on_startup;
    cx.spawn(async move |cx| {
        restore(behavior, app_state.clone(), cx).await;
        if cx.update(|cx| cx.windows().is_empty()) {
            let untitled = behavior == RestoreOnStartupBehavior::EmptyTab;
            cx.update(|cx| open_window(untitled, app_state, cx)).await?;
        }
        Ok(())
    })
}

/// File > New Window, and a click on the Dock icon with no window open.
pub fn new_window(cx: &mut App) {
    let untitled = WorkspaceSettings::get_global(cx).on_new_window == OnNewWindow::EmptyTab;
    open_window(untitled, AppState::global(cx), cx).detach_and_log_err(cx);
}

/// A new window, with an untitled file in it or nothing (which shows the start page).
fn open_window(untitled: bool, app_state: Arc<AppState>, cx: &mut App) -> Task<anyhow::Result<()>> {
    workspace::open_new(
        OpenOptions::default(),
        app_state,
        cx,
        move |workspace, window, cx| {
            if untitled {
                editor::Editor::new_file(workspace, &Default::default(), window, cx);
            }
        },
    )
}

/// The local files among the URLs Finder (or `open -a NewVim`) hands over.
pub fn file_paths(urls: Vec<String>) -> Vec<PathBuf> {
    urls.into_iter()
        .filter_map(|url| url::Url::parse(&url).ok()?.to_file_path().ok())
        .collect()
}

/// The setting keys in `newvim://settings/<key>` links, e.g. `theme.mode`.
pub fn setting_links(urls: &[String]) -> Vec<String> {
    urls.iter()
        .filter_map(|url| {
            let url = url::Url::parse(url).ok()?;
            let key = url.path().trim_start_matches('/');
            (url.scheme() == "newvim" && url.host_str() == Some("settings") && !key.is_empty())
                .then(|| key.to_string())
        })
        .collect()
}

#[derive(Debug, PartialEq)]
enum Restore {
    LastSession(String),
    LastWorkspace,
    Nothing,
}

/// The saved windows a launch without paths reopens. Like Zed, a first session (no
/// previous id) falls back to the last workspace.
fn restore_target(behavior: RestoreOnStartupBehavior, last_session: Option<&str>) -> Restore {
    match (behavior, last_session) {
        (RestoreOnStartupBehavior::LastSession, Some(id)) => Restore::LastSession(id.into()),
        (RestoreOnStartupBehavior::LastSession | RestoreOnStartupBehavior::LastWorkspace, _) => {
            Restore::LastWorkspace
        }
        (RestoreOnStartupBehavior::EmptyTab | RestoreOnStartupBehavior::Launchpad, _) => {
            Restore::Nothing
        }
    }
}

async fn restore(behavior: RestoreOnStartupBehavior, app_state: Arc<AppState>, cx: &mut AsyncApp) {
    let (db, target, window_stack) = cx.update(|cx| {
        let session = app_state.session.read(cx);
        (
            WorkspaceDb::global(cx),
            restore_target(behavior, session.last_session_id()),
            session.last_session_window_stack(),
        )
    });
    let fs = app_state.fs.as_ref();
    let locations = match target {
        Restore::Nothing => return,
        Restore::LastWorkspace => workspace::last_opened_workspace_location(&db, fs)
            .await
            .map(|(workspace_id, location, paths)| {
                vec![SessionWorkspace {
                    workspace_id,
                    location,
                    paths,
                    window_id: None,
                }]
            }),
        Restore::LastSession(id) => {
            let ordered = window_stack.is_some();
            workspace::last_session_workspace_locations(&db, &id, window_stack, fs)
                .await
                .map(|mut locations| {
                    // Listed front to back: open the front window last so it stays in front.
                    if ordered {
                        locations.reverse();
                    }
                    locations
                })
        }
    };
    let windows = cx.update(|cx| {
        workspace::read_serialized_multi_workspaces(locations.unwrap_or_default(), cx)
    });
    for window in windows {
        // Remote windows are left in the recent list, so launching never connects to
        // another machine on its own.
        if !matches!(
            window.active_workspace.location,
            SerializedWorkspaceLocation::Local
        ) {
            continue;
        }
        if let Err(error) = workspace::restore_multiworkspace(window, app_state.clone(), cx).await {
            log::error!("failed to restore a window: {error:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn finder_urls_become_local_paths() {
        let urls = vec![
            "file:///Users/me/notes/a%20b.md".to_string(),
            "file:///Users/me/project/".to_string(),
            "https://example.com/file.txt".to_string(),
            "not a url".to_string(),
        ];
        assert_eq!(
            file_paths(urls),
            [
                PathBuf::from("/Users/me/notes/a b.md"),
                PathBuf::from("/Users/me/project/"),
            ]
        );
    }

    #[test]
    fn setting_links_become_setting_keys() {
        let urls = [
            "newvim://settings/theme.mode",
            "newvim://settings/",
            "newvim://schemas/settings",
            "zed://settings/theme.mode",
            "file:///Users/me/a.md",
        ]
        .map(String::from);
        assert_eq!(setting_links(&urls), ["theme.mode"]);
    }

    #[test]
    fn restore_on_startup_picks_what_to_reopen() {
        use RestoreOnStartupBehavior::*;
        assert_eq!(
            restore_target(LastSession, Some("s1")),
            Restore::LastSession("s1".into())
        );
        assert_eq!(restore_target(LastSession, None), Restore::LastWorkspace);
        assert_eq!(
            restore_target(LastWorkspace, Some("s1")),
            Restore::LastWorkspace
        );
        assert_eq!(restore_target(Launchpad, Some("s1")), Restore::Nothing);
        assert_eq!(restore_target(EmptyTab, Some("s1")), Restore::Nothing);
    }
}

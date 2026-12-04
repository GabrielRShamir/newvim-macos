//! Offline workspace navigation and read-only local Git views.
mod git_views;

use diagnostics::items::DiagnosticIndicator;
use gpui::{App, AppContext as _, Context, Entity, Render, Window};
use newvim_module::Module;
use platform_title_bar::{PlatformTitleBar, TitleBarSettings};
use settings::SettingsStore;
use ui::prelude::*;
use workspace::{Pane, Workspace};

pub use diagnostics::Deploy as ShowDiagnostics;
pub use git_views::{Diff, Status};
pub use tab_switcher::Toggle as SwitchTab;

pub const MODULE: Module = Module::new(
    "workspace-tools",
    "Project title, symbols, tab switcher, diagnostics and local Git changes",
    init,
)
.keymap(newvim_module::Keymap::Inline(
    r#"[{"context": "Workspace", "bindings": {"ctrl-shift-g": "git::Status"}}]"#,
));

fn init(cx: &mut App) {
    outline::init(cx);
    project_symbols::init(cx);
    tab_switcher::init(cx);
    diagnostics::init(cx);
    cx.observe_new(|pane: &mut Pane, window, cx| {
        let Some(window) = window else { return };
        let controls = cx.new(|_| diagnostics::ToolbarControls::new());
        pane.toolbar().update(cx, |toolbar, cx| {
            toolbar.add_item(controls, window, cx);
        });
    })
    .detach();
    cx.observe_new(|workspace: &mut Workspace, window, cx| {
        let Some(window) = window else { return };
        git_views::register(workspace);
        let indicator = cx.new(|cx| DiagnosticIndicator::new(workspace, cx));
        workspace.status_bar().update(cx, |bar, cx| {
            bar.add_left_item(indicator, window, cx);
        });
        apply_title_bar(workspace, window, cx);
        cx.observe_global_in::<SettingsStore>(window, apply_title_bar)
            .detach();
        cx.observe_window_bounds(window, apply_title_bar).detach();
    })
    .detach();
}

fn apply_title_bar(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let visible = TitleBarSettings::is_title_bar_visible(window, cx);
    if !visible {
        workspace.clear_titlebar_item(window, cx);
    } else if workspace.titlebar_item().is_none() {
        let bar =
            cx.new(|cx| PlatformTitleBar::new("project-title", cx).without_system_window_tabs());
        workspace.set_titlebar_item(cx.new(|_| ProjectTitle(bar)).into(), window, cx);
    }
    #[cfg(target_os = "macos")]
    window.set_native_titlebar_visibility(visible);
}

struct ProjectTitle(Entity<PlatformTitleBar>);

impl Render for ProjectTitle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Workspace already formats the native title for active-file, folder and branch changes.
        let label = Label::new(window.window_title())
            .truncate()
            .size(LabelSize::Small);
        self.0.update(cx, |bar, _| {
            bar.set_children([h_flex()
                .flex_1()
                .justify_center()
                .child(label)
                .into_any_element()]);
        });
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor::Editor;
    use gpui::{Action as _, TestAppContext};
    use project::Project;
    use std::path::Path;
    use workspace::{AppState, MultiWorkspace};

    #[gpui::test]
    async fn workspace_actions_open_diagnostics_and_read_only_git_reports(cx: &mut TestAppContext) {
        let state = cx.update(|cx| {
            let state = AppState::test(cx);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            editor::init(cx);
            init(cx);
            state
        });
        let root = Path::new("/repository");
        state
            .fs
            .as_fake()
            .insert_tree(root, serde_json::json!({".git": {}}))
            .await;
        let project = Project::test(state.fs.clone(), [root], cx).await;
        project
            .update(cx, |project, cx| project.git_scans_complete(cx))
            .await;
        let (multi, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
        let workspace = multi.read_with(cx, |multi, _| multi.workspace().clone());
        assert!(workspace.read_with(cx, |ws, _| ws.titlebar_item().is_some()));

        cx.dispatch_action(ShowDiagnostics);
        workspace.read_with(cx, |ws, cx| {
            assert_eq!(
                ws.active_item(cx).unwrap().tab_content_text(0, cx).as_ref(),
                "Diagnostics"
            );
        });
        for (action, name) in [
            (Status.boxed_clone(), "Git Status"),
            (Diff.boxed_clone(), "Git Diff"),
        ] {
            cx.update(|window, cx| window.dispatch_action(action, cx));
            cx.run_until_parked();
            workspace.read_with(cx, |ws, cx| {
                let editor = ws.active_item_as::<Editor>(cx).unwrap();
                assert_eq!(editor.read(cx).title(cx), format!("{name} — repository"));
                assert!(editor.read(cx).read_only(cx));
                assert!(!editor.read(cx).text(cx).is_empty());
            });
        }
    }

    #[gpui::test]
    async fn git_shortcut_opens_read_only_status(cx: &mut TestAppContext) {
        let state = cx.update(|cx| {
            let state = AppState::test(cx);
            theme_settings::init(theme::LoadThemes::JustBase, cx);
            editor::init(cx);
            init(cx);
            let newvim_module::Keymap::Inline(keymap) = MODULE.keymap else {
                panic!("workspace-tools must override the unavailable Git panel shortcut");
            };
            cx.bind_keys(settings::KeymapFile::load_panic_on_failure(keymap, cx));
            state
        });
        let root = Path::new("/repository");
        state
            .fs
            .as_fake()
            .insert_tree(root, serde_json::json!({".git": {}}))
            .await;
        let project = Project::test(state.fs.clone(), [root], cx).await;
        project
            .update(cx, |project, cx| project.git_scans_complete(cx))
            .await;
        let (multi, cx) =
            cx.add_window_view(|window, cx| MultiWorkspace::test_new(project, window, cx));
        let workspace = multi.read_with(cx, |multi, _| multi.workspace().clone());

        cx.simulate_keystrokes("ctrl-shift-g");
        workspace.read_with(cx, |ws, cx| {
            let editor = ws
                .active_item_as::<Editor>(cx)
                .expect("Git shortcut did not open a report");
            assert_eq!(editor.read(cx).title(cx), "Git Status — repository");
            assert!(editor.read(cx).read_only(cx));
        });

        cx.dispatch_action(SwitchTab::default());
        workspace.read_with(cx, |ws, cx| {
            assert!(ws.active_modal::<tab_switcher::TabSwitcher>(cx).is_some());
        });
        workspace.update_in(cx, |ws, window, cx| {
            ws.hide_modal(window, cx);
        });
        cx.dispatch_action(workspace::ToggleProjectSymbols);
        workspace.update_in(cx, |ws, window, cx| {
            assert!(ws.has_active_modal(window, cx));
        });
    }
}

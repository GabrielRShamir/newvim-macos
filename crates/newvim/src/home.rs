//! The empty workspace launcher and its recent local projects.

use gpui::{Action, AppContext as _, FocusHandle, WeakEntity};
use settings::{DefaultOpenBehavior, Settings as _};
use ui::{ButtonLike, TintColor, Tooltip, prelude::*};
use util::{ResultExt as _, paths::PathExt as _};
use workspace::{
    AppState, LaunchpadPage, OpenMode, RecentWorkspace, SerializedWorkspaceLocation, Workspace,
    WorkspaceDb, WorkspaceSettings, welcome::OpenRecentProject,
};

/// As many as the start page key bindings reach (cmd-1 to cmd-5).
const RECENT_LIMIT: usize = 5;

pub fn init(cx: &mut App) {
    cx.set_global(LaunchpadPage(|workspace, window, cx| {
        let home = cx.new(|cx| Home::new(workspace, window, cx));
        let focus_handle = home.read(cx).focus_handle.clone();
        (home.into(), focus_handle)
    }));
}

struct Home {
    workspace: WeakEntity<Workspace>,
    focus_handle: FocusHandle,
    /// Local folders, newest first. `None` until read from the database.
    recent: Option<Vec<RecentWorkspace>>,
}

impl Home {
    fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let fs = AppState::global(cx).fs.clone();
        let db = WorkspaceDb::global(cx);
        cx.spawn_in(window, async move |home, cx| {
            let recent = db
                .recent_project_workspaces(fs.as_ref())
                .await
                .log_err()
                .unwrap_or_default();
            home.update(cx, |home, cx| {
                // Remote folders need a connection first; the start page only lists local ones.
                home.recent = Some(
                    recent
                        .into_iter()
                        .filter(|recent| {
                            matches!(recent.location, SerializedWorkspaceLocation::Local)
                        })
                        .take(RECENT_LIMIT)
                        .collect(),
                );
                cx.notify();
            })
            .ok();
        })
        .detach();
        Self {
            workspace,
            focus_handle: cx.focus_handle(),
            recent: None,
        }
    }

    fn open_recent(
        &mut self,
        action: &OpenRecentProject,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(recent) = self
            .recent
            .as_ref()
            .and_then(|recent| recent.get(action.index))
        else {
            return;
        };
        let paths = recent.paths.paths().to_vec();
        let open_mode = match WorkspaceSettings::get_global(cx).default_open_behavior {
            DefaultOpenBehavior::ExistingWindow => OpenMode::Activate,
            DefaultOpenBehavior::NewWindow => OpenMode::NewWindow,
        };
        self.workspace
            .update(cx, |workspace, cx| {
                workspace
                    .open_workspace_for_paths(open_mode, paths, window, cx)
                    .detach_and_log_err(cx);
            })
            .log_err();
    }
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = &self.focus_handle;
        let colors = cx.theme().colors();
        let start = v_flex()
            .w(rems(12.))
            .max_w_full()
            .gap_2()
            .child(start_button(
                "open",
                "Open File or Folder…",
                IconName::FolderOpen,
                ButtonStyle::Tinted(TintColor::Accent),
                &workspace::Open::DEFAULT,
                focus,
            ))
            .child(start_button(
                "new-file",
                "New File",
                IconName::Plus,
                ButtonStyle::Outlined,
                &workspace::NewFile,
                focus,
            ));

        let recent = v_flex()
            .flex_basis(rems(15.))
            .flex_grow(1.)
            .min_w_0()
            .gap_2()
            .child(Label::new("Recent Projects").weight(gpui::FontWeight::SEMIBOLD))
            .children(self.recent.as_ref().map(|recent| {
                if recent.is_empty() {
                    return div()
                        .child(
                            Label::new("No recent projects")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                        .into_any_element();
                }

                v_flex()
                    .children(
                        recent
                            .iter()
                            .enumerate()
                            .map(|(index, recent)| recent_row(index, recent, focus)),
                    )
                    .into_any_element()
            }));

        v_flex()
            // Keep the global New File binding and the recent-project number bindings.
            .key_context("Welcome")
            .track_focus(focus)
            .tab_group()
            .on_action(cx.listener(Self::open_recent))
            .size_full()
            .items_center()
            .bg(colors.editor_background)
            .child(
                v_flex()
                    .id("home")
                    .w_full()
                    .max_w(rems(38.))
                    .max_h_full()
                    .px_6()
                    .pt_12()
                    .pb_6()
                    .gap_4()
                    .overflow_y_scroll()
                    .child(
                        Label::new("Workspace")
                            .size(LabelSize::Custom(rems(1.625)))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        h_flex()
                            .items_start()
                            .flex_wrap()
                            .gap_6()
                            .pt_4()
                            .border_t_1()
                            .border_color(colors.border_variant)
                            .child(start)
                            .child(recent),
                    ),
            )
    }
}

fn start_button(
    id: &'static str,
    title: &'static str,
    icon: IconName,
    style: ButtonStyle,
    action: &dyn Action,
    focus: &FocusHandle,
) -> Button {
    let tooltip = Tooltip::for_action_title_in(title, action, focus);
    let action = action.boxed_clone();
    let focus = focus.clone();
    Button::new(id, title)
        .start_icon(Icon::new(icon).size(IconSize::Small))
        .style(style)
        .size(ButtonSize::Large)
        .full_width()
        .tab_index(0_isize)
        .tooltip(tooltip)
        .on_click(move |_, window, cx| focus.dispatch_action(&*action, window, cx))
}

fn recent_row(index: usize, recent: &RecentWorkspace, focus: &FocusHandle) -> ButtonLike {
    let paths = recent.identity_paths.paths();
    let title = paths
        .iter()
        .map(|path| {
            path.file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
        })
        .collect::<Vec<_>>()
        .join(", ");
    let parent = paths
        .first()
        .and_then(|path| path.parent())
        .map(|parent| parent.compact().to_string_lossy().into_owned());
    let action = OpenRecentProject { index };
    let description = parent
        .as_ref()
        .map_or_else(|| title.clone(), |parent| format!("{title}\n{parent}"));
    let tooltip = Tooltip::for_action_title_in(description, &action, focus);
    let focus = focus.clone();
    ButtonLike::new(("recent", index))
        .full_width()
        .height(rems(2.875).into())
        .tab_index(0_isize)
        .aria_label(title.clone())
        .tooltip(tooltip)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    Icon::new(IconName::Folder)
                        .size(IconSize::Small)
                        .color(Color::Muted),
                )
                .child(
                    v_flex()
                        .text_left()
                        .min_w_0()
                        .flex_1()
                        .child(Label::new(title).truncate())
                        .children(parent.map(|parent| {
                            Label::new(parent)
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                                .truncate()
                        })),
                ),
        )
        .on_click(move |_, window, cx| focus.dispatch_action(&action, window, cx))
}

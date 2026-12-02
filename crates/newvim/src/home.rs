//! The start page. A window with nothing open shows it in its empty pane: the wordmark,
//! New File and Open, recent folders, and three keys worth knowing (docs/design/README.md,
//! "Brand surfaces"). Everything on it runs a real action, and shows that action's key.

use gpui::{Action, AppContext as _, FocusHandle, Hsla, WeakEntity, img};
use settings::{DefaultOpenBehavior, Settings as _};
use ui::{ButtonLike, KeyBinding, prelude::*};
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = &self.focus_handle;
        let colors = cx.theme().colors();

        let start = [
            row(
                "new-file",
                IconName::Plus,
                "New File".into(),
                None,
                &workspace::NewFile,
                focus,
                cx,
            ),
            row(
                "open",
                IconName::FolderOpen,
                "Open File or Folder…".into(),
                None,
                &workspace::Open::DEFAULT,
                focus,
                cx,
            ),
        ];

        let recent = self.recent.as_ref().map(|recent| {
            if recent.is_empty() {
                return div()
                    .pl_2()
                    .child(
                        Label::new("Folders you open will be listed here.")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .into_any_element();
            }
            v_flex()
                .children(recent.iter().enumerate().map(|(index, recent)| {
                    let paths = recent.identity_paths.paths();
                    let names: Vec<String> = paths
                        .iter()
                        .filter_map(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .collect();
                    let parent = paths
                        .first()
                        .and_then(|path| path.parent())
                        .map(|parent| parent.compact().to_string_lossy().into_owned().into());
                    row(
                        ("recent", index),
                        IconName::Folder,
                        names.join(", ").into(),
                        parent,
                        &OpenRecentProject { index },
                        focus,
                        cx,
                    )
                }))
                .into_any_element()
        });

        // Styled as the Vim mode pills (Normal, Insert, Visual), as the design asks.
        let settings: &dyn Action = if cfg!(feature = "settings-ui") {
            &zed_actions::OpenSettings
        } else {
            &zed_actions::OpenSettingsFile
        };
        let hints = [
            key_hint(
                "hint-commands",
                &zed_actions::command_palette::Toggle,
                "Commands",
                (colors.vim_normal_background, colors.vim_normal_foreground),
                focus,
                window,
                cx,
            ),
            key_hint(
                "hint-settings",
                settings,
                "Settings",
                (colors.vim_insert_background, colors.vim_insert_foreground),
                focus,
                window,
                cx,
            ),
            #[cfg(feature = "welcome")]
            Some(editing_style_hint(
                (colors.vim_visual_background, colors.vim_visual_foreground),
                focus,
                cx,
            )),
        ];

        v_flex()
            // The start page key bindings: cmd-n, and cmd-1 to cmd-5 for recent folders.
            .key_context("Welcome")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::open_recent))
            .size_full()
            .items_center()
            .justify_center()
            .bg(colors.editor_background)
            .child(
                v_flex()
                    .id("home")
                    .w(rems(26.))
                    .max_w_full()
                    .max_h_full()
                    .p_6()
                    .gap_6()
                    .overflow_y_scroll()
                    .child(
                        h_flex().justify_center().child(
                            // 640×256 art at 320×128 points: one pixel per device pixel on
                            // Retina, so it is never resampled (blurred).
                            img("images/newvim_wordmark.png")
                                .flex_none()
                                .w(px(320.))
                                .h(px(128.))
                                .rounded_md(),
                        ),
                    )
                    .child(section("Start").children(start))
                    .children(recent.map(|recent| section("Recent").child(recent)))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_center()
                            .gap_x_4()
                            .gap_y_1()
                            .children(hints.into_iter().flatten()),
                    ),
            )
    }
}

fn section(title: &'static str) -> gpui::Div {
    v_flex().gap_0p5().child(
        div()
            .pl_2()
            .pb_1()
            .child(Label::new(title).size(LabelSize::Small).color(Color::Muted)),
    )
}

/// One line of the start page: icon, title, a muted detail, and the action's key binding.
fn row(
    id: impl Into<ElementId>,
    icon: IconName,
    title: SharedString,
    detail: Option<SharedString>,
    action: &dyn Action,
    focus: &FocusHandle,
    cx: &App,
) -> AnyElement {
    let key_binding = KeyBinding::for_action_in(action, focus, cx).size(rems_from_px(12_f32));
    let (action, focus) = (action.boxed_clone(), focus.clone());
    ButtonLike::new(id)
        .full_width()
        .size(ButtonSize::Large)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .gap_2()
                .child(Icon::new(icon).size(IconSize::Small).color(Color::Muted))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(Label::new(title).truncate())
                        .children(detail.map(|detail| {
                            Label::new(detail)
                                .size(LabelSize::Small)
                                .color(Color::Muted)
                                .truncate()
                        })),
                )
                .child(key_binding),
        )
        .on_click(move |_, window, cx| focus.dispatch_action(&*action, window, cx))
        .into_any_element()
}

/// A key worth knowing, in a mode pill. `None` when the key is unbound.
fn key_hint(
    id: &'static str,
    action: &dyn Action,
    what: &'static str,
    mode_colors: (Hsla, Hsla),
    focus: &FocusHandle,
    window: &Window,
    cx: &App,
) -> Option<AnyElement> {
    let (background, foreground) = pill_colors(mode_colors, cx);
    let key_binding = KeyBinding::for_action_in(action, focus, cx)
        .size(rems_from_px(12_f32))
        .color(Color::Custom(foreground));
    key_binding.has_binding(window).then(|| {
        hint(
            id,
            key_binding,
            what,
            background,
            action.boxed_clone(),
            focus,
            cx,
        )
    })
}

/// The current editing style in a pill; opens the page that changes it.
#[cfg(feature = "welcome")]
fn editing_style_hint(mode_colors: (Hsla, Hsla), focus: &FocusHandle, cx: &App) -> AnyElement {
    let (background, foreground) = pill_colors(mode_colors, cx);
    let style = Label::new(newvim_welcome::Style::current(cx).name().to_uppercase())
        .size(LabelSize::XSmall)
        .weight(gpui::FontWeight::BOLD)
        .color(Color::Custom(foreground));
    hint(
        "hint-editing-style",
        style,
        "Editing style",
        background,
        newvim_welcome::EditingStyle.boxed_clone(),
        focus,
        cx,
    )
}

/// A pill, then what it does. Clicking either runs the action.
fn hint(
    id: &'static str,
    pill: impl IntoElement,
    what: &'static str,
    background: Hsla,
    action: Box<dyn Action>,
    focus: &FocusHandle,
    cx: &App,
) -> AnyElement {
    let focus = focus.clone();
    h_flex()
        .id(id)
        .gap_1p5()
        .p_0p5()
        .rounded_sm()
        .cursor_pointer()
        .hover(|this| this.bg(cx.theme().colors().element_hover))
        .child(
            h_flex()
                .h_5()
                .px_1p5()
                .rounded_sm()
                .bg(background)
                .child(pill),
        )
        .child(Label::new(what).size(LabelSize::Small).color(Color::Muted))
        .on_click(move |_, window, cx| focus.dispatch_action(&*action, window, cx))
        .into_any_element()
}

/// A theme without mode pill colors gets plain keys, as the status bar does.
fn pill_colors((background, foreground): (Hsla, Hsla), cx: &App) -> (Hsla, Hsla) {
    if background.is_transparent() || foreground.is_transparent() {
        let colors = cx.theme().colors();
        (colors.element_background, colors.text)
    } else {
        (background, foreground)
    }
}

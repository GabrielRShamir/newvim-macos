//! The status-bar mode pill for screens that are not text editors: START on the
//! empty start page, or what the active item asks for (Settings shows SETTINGS
//! through `Item::mode_pill_label`). In a text editor the Vim pill takes over.

use gpui::{FontWeight, Subscription, WeakEntity};
use ui::prelude::*;
use workspace::{HideStatusItem, ItemHandle, StatusItemView, Workspace};

pub struct ModePill {
    workspace: WeakEntity<Workspace>,
    _project: Subscription,
}

impl ModePill {
    pub fn new(workspace: &Workspace, cx: &mut Context<Self>) -> Self {
        Self {
            workspace: workspace.weak_handle(),
            // Opening or closing a folder switches the empty pane between the start page and a blank pane.
            _project: cx.observe(workspace.project(), |_, _, cx| cx.notify()),
        }
    }
}

impl Render for ModePill {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .workspace
            .upgrade()
            .and_then(|workspace| workspace.read(cx).mode_pill_label(cx));
        let Some(label) = label else {
            return div().hidden().into_any_element();
        };
        // shortcut: the theme's success green with dark ink, as in the mockup; switch to the
        // `newvim.*` mode keys once job 0085 adds them.
        let theme = cx.theme();
        let ink = if theme.appearance.is_light() {
            theme.colors().text
        } else {
            theme.colors().background
        };
        div()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(theme.status().success)
            .child(
                Label::new(label)
                    .size(LabelSize::XSmall)
                    .weight(FontWeight::BOLD)
                    .color(Color::Custom(ink)),
            )
            .into_any_element()
    }
}

impl StatusItemView for ModePill {
    fn set_active_pane_item(
        &mut self,
        _: Option<&dyn ItemHandle>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
    }

    fn hide_setting(&self, _: &App) -> Option<HideStatusItem> {
        // Always on: the design shows the mode on every screen, and it is empty in text editors.
        None
    }
}

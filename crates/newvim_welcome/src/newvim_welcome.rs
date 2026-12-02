//! The "editing style" page: pick how the editor behaves and try it on the spot.
//!
//! Shown once on first launch and any time from the menu. A style is not a mode of this
//! page; choosing one writes three settings (`base_keymap`, `vim_mode`, `helix_mode`),
//! and the practice buffer is an ordinary editor, so what you feel here is what you get.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use editor::Editor;
use fs::Fs;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    Window, actions,
};
use language::language_settings::SoftWrap;
use newvim_module::Module;
use settings::{BaseKeymap, BaseKeymapContent, Settings as _, SettingsContent, SettingsStore};
use ui::prelude::*;
use util::ResultExt as _;
use vim_mode_setting::{HelixModeSetting, VimModeSetting};
use workspace::{
    Workspace,
    item::{Item, ItemEvent},
};

#[cfg(test)]
mod tests;

actions!(
    newvim,
    [
        /// Opens the page for choosing between Standard, Vim, Helix and Emacs editing.
        EditingStyle
    ]
);

pub const MODULE: Module = Module::new(
    "welcome",
    "Editing style picker with a practice buffer, shown on first launch",
    init,
);

const SHOWN_KEY: &str = "newvim_editing_style_shown";

/// How the editor responds to the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Standard,
    Vim,
    Helix,
    Emacs,
}

impl Style {
    pub const ALL: [Style; 4] = [Style::Standard, Style::Vim, Style::Helix, Style::Emacs];

    pub fn name(self) -> &'static str {
        match self {
            Style::Standard => "Standard",
            Style::Vim => "Vim",
            Style::Helix => "Helix",
            Style::Emacs => "Emacs",
        }
    }

    /// One sentence a newcomer can act on.
    pub fn summary(self) -> &'static str {
        match self {
            Style::Standard => "Type and text appears. Shortcuts work like in most apps.",
            Style::Vim => "Keys are commands until you press i. For people who know Vim.",
            Style::Helix => "Select first, then act. For people who know Helix or Kakoune.",
            Style::Emacs => "Type and text appears. Ctrl and Alt chords move and edit.",
        }
    }

    /// A few keys worth trying in the practice buffer.
    pub fn hints(self) -> &'static [(&'static str, &'static str)] {
        let primary = cfg!(target_os = "macos");
        match (self, primary) {
            (Style::Standard, true) => &[
                ("cmd-f", "find"),
                ("cmd-d", "select next match"),
                ("cmd-shift-p", "all commands"),
            ],
            (Style::Standard, false) => &[
                ("ctrl-f", "find"),
                ("ctrl-d", "select next match"),
                ("ctrl-shift-p", "all commands"),
            ],
            (Style::Vim, _) => &[
                ("i", "type text"),
                ("esc", "back to commands"),
                ("dd", "delete a line"),
                (":", "command line"),
            ],
            (Style::Helix, _) => &[
                ("w", "select a word"),
                ("d", "delete the selection"),
                ("i", "type text"),
                ("esc", "back to commands"),
            ],
            (Style::Emacs, _) => &[
                ("ctrl-a", "start of line"),
                ("ctrl-k", "cut to end of line"),
                ("ctrl-y", "paste it back"),
                ("alt-x", "all commands"),
            ],
        }
    }

    /// Text for the practice buffer: short, and worth editing in this style.
    pub fn practice_text(self) -> &'static str {
        match self {
            Style::Standard => {
                "This is a practice buffer. Nothing here is saved.\n\nClick anywhere and type.\nSelect this line and delete it.\nFind every \"line\" in this text, then change them all at once.\n"
            }
            Style::Vim => {
                "This is a practice buffer. Nothing here is saved.\n\nYou are in normal mode: keys are commands.\nMove with h j k l. Delete this line with dd.\nPress i, type something, then press esc.\nUndo with u.\n"
            }
            Style::Helix => {
                "This is a practice buffer. Nothing here is saved.\n\nYou are in normal mode: select, then act.\nPress w to select a word, then d to delete it.\nPress x to select this line, then c to change it.\nUndo with u.\n"
            }
            Style::Emacs => {
                "This is a practice buffer. Nothing here is saved.\n\nType anywhere. Move with ctrl-f, ctrl-b, ctrl-n, ctrl-p.\nCut this line with ctrl-a then ctrl-k, and paste it with ctrl-y.\nSave would be ctrl-x ctrl-s.\n"
            }
        }
    }

    /// The style a combination of settings amounts to.
    pub fn from_settings(vim_mode: bool, helix_mode: bool, base_keymap: BaseKeymap) -> Style {
        if helix_mode {
            Style::Helix
        } else if vim_mode {
            Style::Vim
        } else if base_keymap == BaseKeymap::Emacs {
            Style::Emacs
        } else {
            Style::Standard
        }
    }

    /// The style currently in effect.
    pub fn current(cx: &App) -> Style {
        Style::from_settings(
            VimModeSetting::get_global(cx).0,
            HelixModeSetting::get_global(cx).0,
            *BaseKeymap::get_global(cx),
        )
    }

    /// Write this style into `settings`. Sets all three keys so styles never combine.
    pub fn apply(self, settings: &mut SettingsContent) {
        settings.vim_mode = Some(self == Style::Vim);
        settings.helix_mode = Some(self == Style::Helix);
        settings.base_keymap = Some(match self {
            Style::Emacs => BaseKeymapContent::Emacs,
            _ => BaseKeymapContent::VSCode,
        });
    }
}

fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, window, cx| {
        workspace.register_action(|workspace, _: &EditingStyle, window, cx| {
            EditingStylePage::open(workspace, window, cx);
        });
        let Some(window) = window else { return };
        let store = db::kvp::KeyValueStore::global(cx);
        if store.read_kvp(SHOWN_KEY).log_err().flatten().is_none() {
            // Wait for the window's first tab (a new file, or the file it was opened
            // with) so the page lands in front of it rather than behind.
            let first_item = Rc::new(RefCell::new(None));
            *first_item.borrow_mut() = Some(cx.subscribe_in(&cx.entity(), window, {
                let first_item = first_item.clone();
                move |workspace, _, event: &workspace::Event, window, cx| {
                    if matches!(event, workspace::Event::ItemAdded { .. })
                        && first_item.take().is_some()
                    {
                        EditingStylePage::open(workspace, window, cx);
                    }
                }
            }));
            cx.background_spawn(async move {
                store
                    .write_kvp(SHOWN_KEY.into(), "true".into())
                    .await
                    .log_err();
            })
            .detach();
        }
    })
    .detach();
}

pub struct EditingStylePage {
    focus_handle: FocusHandle,
    practice: Entity<Editor>,
    /// The style the practice text was written for.
    style: Style,
    fs: Arc<dyn Fs>,
    _settings_changed: Subscription,
}

impl EditingStylePage {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let existing = workspace.items_of_type::<Self>(cx).next();
        if let Some(existing) = existing {
            workspace.activate_item(&existing, true, true, window, cx);
            return;
        }
        let fs = workspace.app_state().fs.clone();
        let page = cx.new(|cx| Self::new(fs, window, cx));
        workspace.add_item_to_active_pane(Box::new(page), None, true, window, cx);
    }

    fn new(fs: Arc<dyn Fs>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let style = Style::current(cx);
        let practice = cx.new(|cx| {
            let mut editor = Editor::multi_line(window, cx);
            editor.set_soft_wrap_mode(SoftWrap::EditorWidth, cx);
            editor.set_show_gutter(false, cx);
            Self::reset_practice(&mut editor, style, window, cx);
            editor
        });
        Self {
            focus_handle: cx.focus_handle(),
            practice,
            style,
            fs,
            // The page follows the settings, wherever they were changed: here, in the
            // settings file, or in the settings window.
            _settings_changed: cx.observe_global_in::<SettingsStore>(window, |page, window, cx| {
                let style = Style::current(cx);
                if style != page.style {
                    page.style = style;
                    page.practice.update(cx, |editor, cx| {
                        Self::reset_practice(editor, style, window, cx);
                    });
                }
                cx.notify();
            }),
        }
    }

    fn choose(&mut self, style: Style, window: &mut Window, cx: &mut Context<Self>) {
        settings::update_settings_file(self.fs.clone(), cx, move |settings, _| {
            style.apply(settings)
        });
        let practice = self.practice.focus_handle(cx);
        window.focus(&practice, cx);
    }

    fn reset_practice(
        editor: &mut Editor,
        style: Style,
        window: &mut Window,
        cx: &mut Context<Editor>,
    ) {
        editor.set_text(style.practice_text(), window, cx);
        editor.move_to_beginning(&editor::actions::MoveToBeginning, window, cx);
    }

    fn render_choice(style: Style, selected: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors();
        let (accent, selected_bg, hover_bg) = (
            colors.text_accent,
            colors.element_selected,
            colors.element_hover,
        );
        v_flex()
            .id(style.name())
            .w_full()
            .px_3()
            .py_2()
            .gap_0p5()
            .rounded_sm()
            .border_l_2()
            .border_color(if selected {
                accent
            } else {
                gpui::transparent_black()
            })
            .when(selected, |row| row.bg(selected_bg))
            .hover(|row| row.bg(hover_bg))
            .cursor_pointer()
            .child(Label::new(style.name()).size(LabelSize::Large))
            .child(
                Label::new(style.summary())
                    .size(LabelSize::Small)
                    .color(Color::Muted),
            )
            .on_click(cx.listener(move |page, _, window, cx| page.choose(style, window, cx)))
            .into_any_element()
    }
}

impl Render for EditingStylePage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = Style::current(cx);
        let choices = Style::ALL.map(|style| Self::render_choice(style, style == current, cx));
        let colors = cx.theme().colors();
        let (border, surface) = (colors.border_variant, colors.surface_background);

        let hints = current.hints().iter().map(|(keys, what)| {
            h_flex()
                .gap_1p5()
                .child(
                    div()
                        .px_1p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(border)
                        .bg(surface)
                        .child(Label::new(*keys).size(LabelSize::Small).buffer_font(cx)),
                )
                .child(Label::new(*what).size(LabelSize::Small).color(Color::Muted))
        });

        h_flex()
            .key_context("EditingStyle")
            .track_focus(&self.focus_handle)
            .size_full()
            .justify_center()
            .bg(colors.editor_background)
            .child(
                v_flex()
                    .id("editing-style")
                    .size_full()
                    .max_w(rems(60.))
                    .p_8()
                    .gap_6()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .gap_1()
                            .child(Headline::new("How do you like to edit?").size(HeadlineSize::Large))
                            .child(
                                Label::new("Pick one and try it on the right. You can change it any time from the NewVim menu.")
                                    .color(Color::Muted),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap_6()
                            .child(v_flex().w(rems(17.)).flex_none().gap_1().children(choices))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_3()
                                    .child(
                                        div()
                                            .h(rems(16.))
                                            .w_full()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(border)
                                            .overflow_hidden()
                                            .p_2()
                                            .child(self.practice.clone()),
                                    )
                                    .child(h_flex().flex_wrap().gap_x_4().gap_y_1().children(hints)),
                            ),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("start-editing", "Start editing")
                                .style(ButtonStyle::Filled)
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(
                                        Box::new(workspace::CloseActiveItem {
                                            save_intent: None,
                                            close_pinned: false,
                                        }),
                                        cx,
                                    );
                                }),
                        ),
                    ),
            )
    }
}

impl EventEmitter<ItemEvent> for EditingStylePage {}

impl Focusable for EditingStylePage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Item for EditingStylePage {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        "Editing Style".into()
    }

    fn show_toolbar(&self) -> bool {
        false
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event)
    }
}

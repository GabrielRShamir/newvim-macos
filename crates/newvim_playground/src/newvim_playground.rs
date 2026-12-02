//! The key binding playground: press a key and see what it does and where the binding
//! comes from, in a scratch buffer where nothing can be broken.
//!
//! Rebinding is done by the key bindings window (`keymap_editor`), which records the
//! new keys; the playground only sends you there with the action already selected.

mod key_log;

use editor::Editor;
use gpui::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription,
    Window, actions,
};
use key_log::{KeyLog, Outcome};
use language::language_settings::SoftWrap;
use newvim_module::Module;
use settings::KeybindSource;
use ui::prelude::*;
use workspace::{
    Workspace,
    item::{Item, ItemEvent},
};

actions!(
    newvim,
    [
        /// Opens a scratch buffer that explains every key you press.
        KeyPlayground
    ]
);

pub const MODULE: Module = Module::new(
    "playground",
    "Press a key to see what it does and where it is bound",
    init,
);

const SCRATCH_TEXT: &str = "Press any key or shortcut here.\nThe list on the right shows what it did.\n\nThe quick brown fox jumps over the lazy dog.\nfn main() { println!(\"try motions, selections and edits on me\"); }\n\nNothing in this buffer is saved.\n";

fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &KeyPlayground, window, cx| {
            let existing = workspace.items_of_type::<PlaygroundPage>(cx).next();
            if let Some(existing) = existing {
                workspace.activate_item(&existing, true, true, window, cx);
                return;
            }
            let page = cx.new(|cx| PlaygroundPage::new(window, cx));
            workspace.add_item_to_active_pane(Box::new(page), None, true, window, cx);
        });
    })
    .detach();
}

pub struct PlaygroundPage {
    focus_handle: FocusHandle,
    scratch: Entity<Editor>,
    log: KeyLog,
    _keystrokes: Subscription,
}

impl PlaygroundPage {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scratch = cx.new(|cx| {
            let mut editor = Editor::multi_line(window, cx);
            editor.set_soft_wrap_mode(SoftWrap::EditorWidth, cx);
            editor.set_text(SCRATCH_TEXT, window, cx);
            editor.move_to_beginning(&editor::actions::MoveToBeginning, window, cx);
            editor
        });
        let keystrokes =
            cx.observe_keystrokes(|page, event, window, cx| page.observe(event, window, cx));
        Self {
            focus_handle: cx.focus_handle(),
            scratch,
            log: KeyLog::default(),
            _keystrokes: keystrokes,
        }
    }

    fn observe(
        &mut self,
        event: &gpui::KeystrokeEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Only keys pressed in the scratch buffer are explained.
        if !self.scratch.focus_handle(cx).contains_focused(window, cx) {
            return;
        }
        let os = cx.platform_info().os;
        let pressed = event.keystroke.unparse(os);
        let modifiers = event.keystroke.modifiers;
        let (keys, outcome) = match &event.action {
            Some(action) => {
                // Only the last key of a sequence (`g g`, `ctrl-w h`) is reported, so read the
                // whole sequence, and its origin, from the binding that fired: the latest
                // one for this action that ends in this key and applies in this context.
                // (shortcut: ignores that a deeper context beats a later binding; refine if
                // the playground ever shows the wrong one of two same-action bindings.)
                let keymap = cx.key_bindings();
                let keymap = keymap.borrow();
                let binding = keymap
                    .bindings_for_action(action.as_ref())
                    .rev()
                    .find(|binding| {
                        binding
                            .keystrokes()
                            .last()
                            .is_some_and(|last| last.inner().unparse(os) == pressed)
                            && binding.predicate().is_none_or(|predicate| {
                                predicate.depth_of(&event.context_stack).is_some()
                            })
                    });
                let keys = binding.map_or(pressed, |binding| {
                    let keys: Vec<String> = binding
                        .keystrokes()
                        .iter()
                        .map(|key| key.inner().unparse(os))
                        .collect();
                    keys.join(" ")
                });
                let source = binding
                    .and_then(|binding| binding.meta())
                    .map_or(KeybindSource::Unknown, KeybindSource::from_meta);
                (
                    keys,
                    Outcome::Action {
                        name: action.name().to_string(),
                        source: source_label(source),
                    },
                )
            }
            None if event.keystroke.key_char.is_some()
                && !modifiers.control
                && !modifiers.platform =>
            {
                (
                    event.keystroke.key_char.clone().unwrap_or(pressed),
                    Outcome::Typed,
                )
            }
            None => (pressed, Outcome::Unbound),
        };
        self.log.record(keys, outcome);
        cx.notify();
    }

    fn render_entry(index: usize, entry: &key_log::Entry, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors();
        let (border, surface) = (colors.border_variant, colors.surface_background);
        let keys = div()
            .px_1p5()
            .rounded_sm()
            .border_1()
            .border_color(border)
            .bg(surface)
            .child(
                Label::new(entry.keys.clone())
                    .size(LabelSize::Small)
                    .buffer_font(cx),
            );
        let row = h_flex().w_full().gap_2().py_1().items_start().child(keys);
        match &entry.outcome {
            Outcome::Action { name, source } => {
                let action = name.clone();
                row.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(Label::new(command_palette::humanize_action_name(name)))
                        .child(
                            Label::new(*source)
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                )
                .child(
                    Button::new(("rebind", index), "Change…")
                        .label_size(LabelSize::Small)
                        .on_click(move |_, window, cx| {
                            let action = zed_actions::ChangeKeybinding {
                                action: action.clone(),
                            };
                            window.dispatch_action(Box::new(action), cx);
                        }),
                )
            }
            Outcome::Typed => row.child(Label::new("typed text").color(Color::Muted)),
            Outcome::Unbound => row.child(Label::new("not bound to anything").color(Color::Muted)),
        }
        .into_any_element()
    }
}

/// Where a binding comes from, in the words the settings use.
fn source_label(source: KeybindSource) -> &'static str {
    match source {
        KeybindSource::User => "from your key bindings",
        KeybindSource::Vim => "from Vim mode",
        KeybindSource::Base => "from your editing style's keymap",
        KeybindSource::Default => "built in",
        KeybindSource::Unknown => "built in",
    }
}

impl Render for PlaygroundPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries: Vec<AnyElement> = self
            .log
            .entries()
            .iter()
            .enumerate()
            .map(|(index, entry)| Self::render_entry(index, entry, cx))
            .collect();
        let colors = cx.theme().colors();
        let border = colors.border_variant;

        h_flex()
            .key_context("KeyPlayground")
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(colors.editor_background)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p_6()
                    .gap_3()
                    .child(Headline::new("Key binding playground").size(HeadlineSize::Large))
                    .child(
                        Label::new("Click in the box and press keys. Each press shows what it did and where that binding comes from.")
                            .color(Color::Muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .rounded_md()
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(self.scratch.clone()),
                    ),
            )
            .child(
                v_flex()
                    .id("key-log")
                    .w(rems(24.))
                    .flex_none()
                    .h_full()
                    .p_6()
                    .gap_1()
                    .border_l_1()
                    .border_color(border)
                    .overflow_y_scroll()
                    .when(entries.is_empty(), |log| {
                        log.child(Label::new("Nothing pressed yet.").color(Color::Muted))
                    })
                    .children(entries),
            )
    }
}

impl EventEmitter<ItemEvent> for PlaygroundPage {}

impl Focusable for PlaygroundPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        // Focus goes straight to the scratch buffer: the page is for pressing keys.
        self.scratch.focus_handle(cx)
    }
}

impl Item for PlaygroundPage {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        "Key Playground".into()
    }

    fn show_toolbar(&self) -> bool {
        false
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event)
    }
}

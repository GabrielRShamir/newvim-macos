//! A page that shows every arcade piece and `newvim.*` colour in the current theme,
//! so a theme change can be checked by eye in dark and light.

use gpui::{EventEmitter, FocusHandle, Focusable, Hsla, actions};
use theme::ThemeColors;
use ui::prelude::*;
use workspace::{
    Workspace,
    item::{Item, ItemEvent},
};

use crate::{KeyChip, ModePill, PillMode, PixelSize, PixelText, Scanline};

actions!(
    newvim,
    [
        /// Opens a page showing the arcade pieces and theme colours.
        ShowArcadeSwatches
    ]
);

pub(crate) fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &ShowArcadeSwatches, window, cx| {
            let existing = workspace.items_of_type::<SwatchPage>(cx).next();
            if let Some(existing) = existing {
                workspace.activate_item(&existing, true, true, window, cx);
                return;
            }
            let page = cx.new(|cx| SwatchPage {
                focus_handle: cx.focus_handle(),
                sweeps: 0,
            });
            workspace.add_item_to_active_pane(Box::new(page), None, true, window, cx);
        });
    })
    .detach();
}

struct SwatchPage {
    focus_handle: FocusHandle,
    /// Bumped to give the scanline a new id, which replays the sweep.
    sweeps: usize,
}

fn newvim_colors(c: &ThemeColors) -> [(&'static str, Hsla); 13] {
    [
        ("newvim.desk.background", c.newvim_desk_background),
        ("newvim.well.background", c.newvim_well_background),
        ("newvim.cartridge.background", c.newvim_cartridge_background),
        ("newvim.cartridge.border", c.newvim_cartridge_border),
        ("newvim.title.foreground", c.newvim_title_foreground),
        ("newvim.key_chip.background", c.newvim_key_chip_background),
        ("newvim.key_chip.foreground", c.newvim_key_chip_foreground),
        ("newvim.key_chip.border", c.newvim_key_chip_border),
        ("newvim.scanline", c.newvim_scanline),
        ("newvim.bezel.background", c.newvim_bezel_background),
        ("newvim.bezel.foreground", c.newvim_bezel_foreground),
        ("newvim.crt.background", c.newvim_crt_background),
        (
            "newvim.changed_line.background",
            c.newvim_changed_line_background,
        ),
    ]
}

fn caption(text: &'static str) -> Label {
    Label::new(text).size(LabelSize::Small).color(Color::Muted)
}

impl Render for SwatchPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors();
        let swatches = newvim_colors(colors).map(|(name, color)| {
            h_flex()
                .w(px(300.))
                .gap_2()
                .child(
                    div()
                        .size(px(28.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(colors.border)
                        .bg(color),
                )
                .child(Label::new(name).size(LabelSize::Small).buffer_font(cx))
        });

        let section = |title: &'static str| {
            v_flex()
                .gap_3()
                .child(PixelText::new(title, PixelSize::Px16))
        };

        v_flex()
            .id("arcade-swatches")
            .track_focus(&self.focus_handle)
            .size_full()
            .overflow_y_scroll()
            .bg(colors.newvim_desk_background)
            .p_8()
            .gap_8()
            .child(
                v_flex()
                    .gap_2()
                    .child(PixelText::new("NewVim Arcade", PixelSize::Px32))
                    .child(PixelText::new("Pixel 24", PixelSize::Px24))
                    .child(PixelText::new("Pixel 16", PixelSize::Px16).color(colors.text))
                    .child(caption(
                        "Silkscreen at 16, 24 and 32 px only. Chips and pills use IBM Plex Sans caps.",
                    )),
            )
            .child(
                section("Keys and modes").child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(KeyChip::new("⌘O"))
                        .child(KeyChip::new("⌘N"))
                        .child(KeyChip::new("⌘⇧D"))
                        .child(KeyChip::new("esc").large())
                        .child(div().w_4())
                        .child(ModePill::new(PillMode::Normal))
                        .child(ModePill::new(PillMode::Insert))
                        .child(ModePill::new(PillMode::Replace))
                        .child(ModePill::new(PillMode::Visual)),
                ),
            )
            .child(
                section("Cartridge and scanline").child(
                    h_flex()
                        .gap_4()
                        .child(
                            v_flex()
                                .relative()
                                .overflow_hidden()
                                .w(px(280.))
                                .p_4()
                                .gap_1()
                                .rounded(px(8.))
                                .border_1()
                                .border_color(colors.newvim_cartridge_border)
                                .bg(colors.newvim_cartridge_background)
                                .child(Label::new("Org"))
                                .child(caption("Org mode; outlines for Markdown"))
                                .child(Scanline::new(("sweep", self.sweeps))),
                        )
                        .child(
                            Button::new("sweep-again", "Sweep again").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.sweeps += 1;
                                    cx.notify();
                                },
                            )),
                        ),
                ),
            )
            .child(
                section("Focus is not selection").child(
                    h_flex()
                        .gap_4()
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .border_2()
                                .border_color(colors.border_focused)
                                .child(Label::new("Focused")),
                        )
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(cx.theme().players().local().selection)
                                .child(Label::new("Selected text")),
                        )
                        .child(
                            div()
                                .px_3()
                                .py_2()
                                .rounded(px(6.))
                                .bg(colors.newvim_changed_line_background)
                                .child(Label::new("Changed line")),
                        ),
                ),
            )
            .child(
                section("Console").child(
                    h_flex()
                        .p_3()
                        .gap_3()
                        .w(px(420.))
                        .rounded(px(10.))
                        .bg(colors.newvim_bezel_background)
                        .child(
                            div()
                                .flex_1()
                                .p_3()
                                .rounded(px(6.))
                                .bg(colors.newvim_crt_background)
                                .child(PixelText::new("Press start", PixelSize::Px16)),
                        )
                        .child(
                            div()
                                .text_color(colors.newvim_bezel_foreground)
                                .text_size(px(11.))
                                .font_weight(gpui::FontWeight::BOLD)
                                .child("NEWVIM"),
                        ),
                ),
            )
            .child(
                section("Theme keys").child(
                    h_flex()
                        .flex_wrap()
                        .gap_3()
                        .p_4()
                        .rounded(px(8.))
                        .bg(colors.newvim_well_background)
                        .children(swatches),
                ),
            )
    }
}

impl EventEmitter<ItemEvent> for SwatchPage {}

impl Focusable for SwatchPage {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Item for SwatchPage {
    type Event = ItemEvent;

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        "Arcade Swatches".into()
    }

    fn show_toolbar(&self) -> bool {
        false
    }

    fn to_item_events(event: &Self::Event, f: &mut dyn FnMut(ItemEvent)) {
        f(*event)
    }
}

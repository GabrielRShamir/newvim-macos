//! Shared pieces of NewVim's arcade look, used by the start page and Settings.
//!
//! Every colour comes from a theme key (`newvim.*` or `vim.*`), so the pieces follow
//! NewVim Arcade, the light theme and any user theme. The pixel font is only ever drawn
//! at 16, 24 or 32 px; small labels use IBM Plex Sans caps instead (docs/design/README.md).

mod swatches;

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, ElementId, FontWeight, Hsla, linear_color_stop, linear_gradient,
    relative,
};
use newvim_module::Module;
use ui::prelude::*;

pub use swatches::ShowArcadeSwatches;

/// The bundled pixel font (assets/fonts/silkscreen, SIL Open Font License).
pub const PIXEL_FONT: &str = "Silkscreen";
/// The bundled UI font, used for chips and pills where pixel type would be too small to read.
pub const CHIP_FONT: &str = "IBM Plex Sans";

pub const MODULE: Module = Module::new(
    "arcade",
    "A page that shows the arcade pieces and theme colours",
    swatches::init,
);

/// The only sizes the pixel font is drawn at: it is built on a 8 px grid and smears in between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelSize {
    Px16,
    Px24,
    Px32,
}

impl PixelSize {
    pub fn px(self) -> Pixels {
        match self {
            Self::Px16 => px(16.),
            Self::Px24 => px(24.),
            Self::Px32 => px(32.),
        }
    }
}

/// A heading in the pixel font. Defaults to the `newvim.title.foreground` colour.
#[derive(IntoElement)]
pub struct PixelText {
    text: SharedString,
    size: PixelSize,
    color: Option<Hsla>,
}

impl PixelText {
    pub fn new(text: impl Into<SharedString>, size: PixelSize) -> Self {
        Self {
            text: text.into(),
            size,
            color: None,
        }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for PixelText {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let size = self.size.px();
        div()
            .font_family(PIXEL_FONT)
            .text_size(size)
            .line_height(size)
            .text_color(
                self.color
                    .unwrap_or(cx.theme().colors().newvim_title_foreground),
            )
            .child(self.text)
    }
}

/// A keyboard shortcut label such as `⌘O`, in IBM Plex Sans caps.
#[derive(IntoElement)]
pub struct KeyChip {
    keys: SharedString,
    large: bool,
}

impl KeyChip {
    /// 11 px. Letters are shown in capitals, as printed on the keycaps.
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self {
            keys: keys.into(),
            large: false,
        }
    }

    /// 12 px, for chips that sit beside body text.
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
}

impl RenderOnce for KeyChip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let size = if self.large { px(12.) } else { px(11.) };
        div()
            .flex_none()
            .px(px(5.))
            .py(px(1.))
            .rounded(px(4.))
            .border_1()
            .border_color(colors.newvim_key_chip_border)
            .bg(colors.newvim_key_chip_background)
            .text_color(colors.newvim_key_chip_foreground)
            .font_family(CHIP_FONT)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(size)
            .line_height(size + px(4.))
            .child(SharedString::from(self.keys.to_uppercase()))
    }
}

/// The editing mode a [`ModePill`] shows. Colours come from the `vim.<mode>.*` theme keys,
/// so the pill matches the one in the editor's status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillMode {
    Normal,
    Insert,
    Replace,
    Visual,
}

impl PillMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "NORMAL",
            Self::Insert => "INSERT",
            Self::Replace => "REPLACE",
            Self::Visual => "VISUAL",
        }
    }
}

/// The mode pill drawn in the status line of every NewVim screen.
#[derive(IntoElement)]
pub struct ModePill {
    mode: PillMode,
}

impl ModePill {
    pub fn new(mode: PillMode) -> Self {
        Self { mode }
    }
}

impl RenderOnce for ModePill {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors();
        let (background, foreground) = match self.mode {
            PillMode::Normal => (colors.vim_normal_background, colors.vim_normal_foreground),
            PillMode::Insert => (colors.vim_insert_background, colors.vim_insert_foreground),
            PillMode::Replace => (colors.vim_replace_background, colors.vim_replace_foreground),
            PillMode::Visual => (colors.vim_visual_background, colors.vim_visual_foreground),
        };
        // Themes without pill colours leave them transparent; fall back to readable defaults.
        let (background, foreground) = if background.is_transparent() {
            (colors.element_background, colors.text)
        } else {
            (background, foreground)
        };
        div()
            .flex_none()
            .px(px(7.))
            .py(px(2.))
            .rounded(px(4.))
            .bg(background)
            .text_color(foreground)
            .font_family(CHIP_FONT)
            .font_weight(FontWeight::BOLD)
            .text_size(px(11.))
            .line_height(px(15.))
            .child(self.mode.label())
    }
}

/// One sweep of scanlines across its parent, as on an arcade screen refreshing.
///
/// Put it last inside a `.relative().overflow_hidden()` container. Give it a new `id` to
/// sweep again. Under Reduce Motion gpui renders the end frame, which is off-screen,
/// so nothing moves.
#[derive(IntoElement)]
pub struct Scanline {
    id: ElementId,
}

impl Scanline {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self { id: id.into() }
    }
}

/// Band width as a fraction of the parent, and the number of steps the band jumps in
/// (stepped like the mockups' `steps(14)`, so it reads as a refresh, not a slide).
const BAND: f32 = 0.45;
const STEPS: f32 = 14.;
/// Stripes are 2 px on, 2 px off; 256 of them cover a 1024 px tall parent.
const STRIPES: usize = 256;

/// Left edge of the band, as a fraction of the parent width, for an animation progress.
fn band_left(delta: f32) -> f32 {
    let stepped = (delta * STEPS).floor() / STEPS;
    -BAND + stepped * (1. + 2. * BAND)
}

impl RenderOnce for Scanline {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let color = cx.theme().colors().newvim_scanline;
        let stripe = linear_gradient(
            90.,
            linear_color_stop(color.opacity(0.), 0.),
            linear_color_stop(color, 0.7),
        );
        v_flex()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(BAND))
            .gap(px(2.))
            .overflow_hidden()
            .children((0..STRIPES).map(|_| div().flex_none().h(px(2.)).w_full().bg(stripe)))
            .with_animation(
                self.id,
                Animation::new(Duration::from_millis(850)),
                |band, delta| band.left(relative(band_left(delta))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_starts_and_ends_off_screen() {
        assert_eq!(band_left(0.), -BAND);
        // The end frame is what Reduce Motion shows, so it must be fully past the right edge.
        assert!(band_left(1.) >= 1.);
        // Stepped: the band holds still between steps.
        assert_eq!(band_left(0.01), band_left(0.07));
    }
}

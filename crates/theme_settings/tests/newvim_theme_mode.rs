//! Code that writes a theme into settings.json for the user must pick NewVim Arcade (D036),
//! not the One Dark name inherited from Zed.

use settings::{SettingsContent, ThemeName, ThemeSelection};
use theme::Appearance;
use theme_settings::{ThemeAppearanceMode, default_theme, set_mode};

#[test]
fn toggling_mode_without_a_theme_block_writes_newvim_arcade() {
    let mut content = SettingsContent::default();
    set_mode(&mut content, ThemeAppearanceMode::Dark);
    let Some(ThemeSelection::Dynamic { mode, dark, .. }) = content.theme.theme else {
        panic!("set_mode should write a light/dark theme pair");
    };
    assert_eq!(mode, ThemeAppearanceMode::Dark);
    assert_eq!(dark, ThemeName("NewVim Arcade".into()));
}

#[test]
fn toggling_mode_from_a_single_theme_writes_newvim_arcade() {
    let mut content = SettingsContent::default();
    content.theme.theme = Some(ThemeSelection::Static(ThemeName("One Light".into())));
    set_mode(&mut content, ThemeAppearanceMode::Dark);
    let Some(ThemeSelection::Dynamic { dark, .. }) = content.theme.theme else {
        panic!("set_mode should write a light/dark theme pair");
    };
    assert_eq!(dark, ThemeName("NewVim Arcade".into()));
}

#[test]
fn missing_theme_falls_back_to_newvim_arcade_in_dark_mode() {
    assert_eq!(default_theme(Appearance::Dark), "NewVim Arcade");
    // The compiled-in last-resort theme is still One Dark: it must always exist.
    assert_eq!(theme::DEFAULT_DARK_THEME, "One Dark");
}

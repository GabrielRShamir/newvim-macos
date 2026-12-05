//! Fresh default settings and the initial user settings template must both resolve
//! the dark theme to "NewVim Arcade".

use gpui::App;
use settings::{SettingsFile, SettingsStore, default_settings, initial_user_settings_content};
use theme::Appearance;
use theme_settings::{ThemeAppearanceMode, ThemeSelection, ThemeSettings};

#[gpui::test]
fn default_settings_resolve_newvim_arcade_dark_theme(cx: &mut App) {
    let store = SettingsStore::new(cx, &default_settings());
    let theme_settings = store.get::<ThemeSettings>(None);

    assert_eq!(
        theme_settings.theme.mode(),
        Some(ThemeAppearanceMode::System)
    );
    assert_eq!(
        theme_settings.theme.name(Appearance::Dark).0.as_ref(),
        "NewVim Arcade"
    );
    assert_eq!(
        theme_settings.theme.name(Appearance::Light).0.as_ref(),
        "NewVim Arcade Light"
    );
}

#[gpui::test]
fn initial_user_settings_resolve_newvim_arcade_dark_theme(cx: &mut App) {
    let mut store = SettingsStore::new(cx, &default_settings());
    store
        .set_user_settings(&initial_user_settings_content(), cx)
        .expect("initial user settings template should parse cleanly");

    let user_theme = store
        .get_content_for_file(SettingsFile::User)
        .and_then(|content| content.theme.theme.clone())
        .map(ThemeSelection::from)
        .expect("initial user settings template should define a theme block");
    assert_eq!(user_theme.mode(), Some(ThemeAppearanceMode::System));
    assert_eq!(
        user_theme.name(Appearance::Dark).0.as_ref(),
        "NewVim Arcade"
    );
    assert_eq!(
        user_theme.name(Appearance::Light).0.as_ref(),
        "NewVim Arcade Light"
    );

    let theme_settings = store.get::<ThemeSettings>(None);
    assert_eq!(
        theme_settings.theme.mode(),
        Some(ThemeAppearanceMode::System)
    );
    assert_eq!(
        theme_settings.theme.name(Appearance::Dark).0.as_ref(),
        "NewVim Arcade"
    );
    assert_eq!(
        theme_settings.theme.name(Appearance::Light).0.as_ref(),
        "NewVim Arcade Light"
    );
}

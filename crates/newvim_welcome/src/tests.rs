use super::*;

#[test]
fn applying_a_style_and_reading_it_back_gives_the_same_style() {
    for style in Style::ALL {
        let mut settings = SettingsContent::default();
        style.apply(&mut settings);
        let base = match settings.base_keymap {
            Some(BaseKeymapContent::Emacs) => BaseKeymap::Emacs,
            _ => BaseKeymap::VSCode,
        };
        let read_back = Style::from_settings(
            settings.vim_mode.unwrap(),
            settings.helix_mode.unwrap(),
            base,
        );
        assert_eq!(read_back, style);
    }
}

#[test]
fn styles_never_combine() {
    // Switching from Helix to Vim must turn Helix off, and so on.
    let mut settings = SettingsContent::default();
    Style::Helix.apply(&mut settings);
    Style::Vim.apply(&mut settings);
    assert_eq!(
        (settings.vim_mode, settings.helix_mode),
        (Some(true), Some(false))
    );
    Style::Emacs.apply(&mut settings);
    assert_eq!(
        (settings.vim_mode, settings.helix_mode),
        (Some(false), Some(false))
    );
    assert_eq!(settings.base_keymap, Some(BaseKeymapContent::Emacs));
    Style::Standard.apply(&mut settings);
    assert_eq!(settings.base_keymap, Some(BaseKeymapContent::VSCode));
}

#[test]
fn helix_wins_over_vim_like_the_editor_does() {
    assert_eq!(
        Style::from_settings(true, true, BaseKeymap::Emacs),
        Style::Helix
    );
    assert_eq!(
        Style::from_settings(true, false, BaseKeymap::Emacs),
        Style::Vim
    );
    assert_eq!(
        Style::from_settings(false, false, BaseKeymap::JetBrains),
        Style::Standard
    );
}

#[test]
fn every_style_has_copy_to_show() {
    for style in Style::ALL {
        assert!(!style.summary().is_empty());
        assert!(style.hints().len() >= 3);
        assert!(style.practice_text().lines().count() >= 4);
    }
}

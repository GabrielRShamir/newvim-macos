//! The bundled NewVim theme must survive the real loader without silently dropping keys
//! (the loader is lenient: a misspelled key just disappears).

use theme_settings::{deserialize_user_theme, refine_theme_family};

const NEWVIM_THEME: &[u8] = include_bytes!("../../../assets/themes/newvim/newvim.json");

#[test]
fn newvim_theme_loads_every_key() {
    let family = deserialize_user_theme(NEWVIM_THEME).expect("theme JSON parses");
    let names: Vec<_> = family.themes.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["NewVim Arcade", "NewVim Arcade Light"]);

    let raw: serde_json::Value = serde_json_lenient::from_slice(NEWVIM_THEME).unwrap();
    for (index, theme) in family.themes.iter().enumerate() {
        let raw_style = raw["themes"][index]["style"].as_object().unwrap();
        let round_trip = serde_json::to_value(&theme.style).unwrap();
        let round_trip = round_trip.as_object().unwrap();
        let dropped: Vec<_> = raw_style
            .keys()
            .filter(|key| round_trip.get(*key).is_none_or(|value| value.is_null()))
            .collect();
        assert!(
            dropped.is_empty(),
            "{}: keys ignored by the loader: {dropped:?}",
            theme.name
        );
    }

    let refined = refine_theme_family(family);
    let arcade = &refined.themes[0];
    assert_eq!(arcade.name.as_ref(), "NewVim Arcade");
    // The new keys reach the refined colours, not the fallbacks.
    let well = arcade.colors().newvim_well_background;
    assert_eq!(well, theme::try_parse_color("#09080bff").unwrap());
    assert_eq!(refined.themes[1].appearance, theme::Appearance::Light);
}

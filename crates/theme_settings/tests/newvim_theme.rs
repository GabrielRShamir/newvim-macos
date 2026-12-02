//! The bundled NewVim theme must survive the real loader without silently dropping keys
//! (the loader is lenient: a misspelled key just disappears).

use theme_settings::{deserialize_user_theme, refine_theme_family};

const NEWVIM_THEME: &[u8] = include_bytes!("../../../assets/themes/newvim/newvim.json");

#[test]
fn newvim_theme_loads_every_key() {
    let family = deserialize_user_theme(NEWVIM_THEME).expect("theme JSON parses");
    assert_eq!(family.themes.len(), 1);
    assert_eq!(family.themes[0].name, "NewVim Arcade");

    let raw: serde_json::Value = serde_json_lenient::from_slice(NEWVIM_THEME).unwrap();
    let raw_style = raw["themes"][0]["style"].as_object().unwrap();
    let round_trip = serde_json::to_value(&family.themes[0].style).unwrap();
    let round_trip = round_trip.as_object().unwrap();
    let dropped: Vec<_> = raw_style
        .keys()
        .filter(|key| round_trip.get(*key).is_none_or(|value| value.is_null()))
        .collect();
    assert!(
        dropped.is_empty(),
        "keys ignored by the loader: {dropped:?}"
    );

    let refined = refine_theme_family(family);
    assert_eq!(refined.themes[0].name.as_ref(), "NewVim Arcade");
}

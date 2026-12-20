use std::rc::Rc;

use gpui_kit::App;
use gpui_kit::component::{Theme, ThemeSet};

const THEME: &str = include_str!("../theme.json");

pub fn apply(cx: &mut App) {
    let themes = serde_json::from_str::<ThemeSet>(THEME).expect("theme.json is valid").themes;
    Theme::update(cx, |theme| {
        for config in themes.into_iter().map(Rc::new) {
            if config.mode.is_dark() {
                theme.dark_theme = config;
            } else {
                theme.light_theme = config;
            }
        }
    });
    Theme::sync_system_appearance(None, cx);
}

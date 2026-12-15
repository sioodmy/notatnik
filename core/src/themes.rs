use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
pub struct Palette {
    pub id: &'static str,
    pub paper: &'static str,
    pub sheet: &'static str,
    pub ink: &'static str,
    pub dim: &'static str,
    pub line: &'static str,
    pub wash: &'static str,
    pub tint: &'static str,
    pub accent: &'static str,
}

#[derive(Deserialize)]
pub struct ThemeFamily {
    pub pl: &'static str,
    pub en: &'static str,
    pub light: Palette,
    pub dark: Palette,
}

pub fn catalog() -> &'static [ThemeFamily] {
    static CATALOG: OnceLock<Vec<ThemeFamily>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../themes/catalog.json"))
            .expect("bundled theme catalog must be valid")
    })
}

pub fn find(id: &str) -> Option<(&'static ThemeFamily, &'static Palette, bool)> {
    catalog().iter().find_map(|family| {
        if family.light.id == id {
            Some((family, &family.light, false))
        } else if family.dark.id == id {
            Some((family, &family.dark, true))
        } else {
            None
        }
    })
}

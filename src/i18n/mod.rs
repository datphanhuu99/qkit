//! Tiny UI translation layer. English source text is the key; `vi.rs` maps it to Vietnamese.
//! The language is read once at startup (see `settings::config`), so changing it needs a restart.
use std::sync::atomic::{AtomicU8, Ordering};

mod vi;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    En,
    Vi,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Vi => "vi",
        }
    }
    pub fn from_code(code: &str) -> Lang {
        if code.trim().eq_ignore_ascii_case("vi") { Lang::Vi } else { Lang::En }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    if LANG.load(Ordering::Relaxed) == 1 { Lang::Vi } else { Lang::En }
}

/// Translate an English source string; unknown keys stay English.
pub fn translate(en: &'static str) -> &'static str {
    translate_to(lang(), en)
}

/// Translate into a specific language (used to confirm a language change before restart).
pub fn translate_to(lang: Lang, en: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Vi => vi::vi(en).unwrap_or(en),
    }
}

/// Replace each `{}`/`{:..}` placeholder in order with the given arguments.
pub fn fill<const N: usize>(template: &str, args: [String; N]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut args = args.into_iter();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        match rest[start..].find('}') {
            Some(end) => {
                match args.next() {
                    Some(a) => out.push_str(&a),
                    None => out.push_str(&rest[start..=start + end]),
                }
                rest = &rest[start + end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

/// `tr!("text")` -> `&'static str`; `tr!("a {} b {}", x, y)` -> `String`.
#[macro_export]
macro_rules! tr {
    ($k:expr) => { $crate::i18n::translate($k) };
    ($k:expr, $($a:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::translate($k), [$(($a).to_string()),+])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_order() {
        assert_eq!(fill("a {} b {}", ["1".into(), "2".into()]), "a 1 b 2");
    }

    #[test]
    fn table_keys_have_matching_placeholders() {
        let src = include_str!("vi.rs");
        for line in src.lines().filter(|l| l.contains("\" => \"")) {
            let (k, v) = line.trim().split_once("\" => \"").unwrap();
            assert_eq!(k.matches("{}").count(), v.matches("{}").count(), "{line}");
        }
    }
}

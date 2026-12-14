//! Interface language: Polish on a Polish system, English everywhere else; can be overridden in Settings.
//!
//! Texts live next to the code that uses them, as a Polish/English pair:
//! `t!("Zapisz", "Save")` gives a `&'static str`, `tf!("{n} plików", "{n} files")` a formatted `String`.

use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Pl,
    En,
}

static POLISH: AtomicBool = AtomicBool::new(false);

/// True when the interface is in Polish.
#[inline]
pub fn pl() -> bool {
    POLISH.load(Ordering::Relaxed)
}

pub fn lang() -> Lang {
    if pl() { Lang::Pl } else { Lang::En }
}

/// Language of the operating system (first preferred locale).
pub fn system() -> Lang {
    match sys_locale::get_locale() {
        Some(l) if l.to_ascii_lowercase().starts_with("pl") => Lang::Pl,
        _ => Lang::En,
    }
}

/// Applies a setting value: "pl", "en", anything else = follow the system.
pub fn apply(setting: &str) {
    let l = match setting {
        "pl" => Lang::Pl,
        "en" => Lang::En,
        _ => system(),
    };
    POLISH.store(l == Lang::Pl, Ordering::Relaxed);
}

/// Picks the Polish or the English text.
#[macro_export]
macro_rules! t {
    ($pl:expr, $en:expr $(,)?) => {
        if $crate::i18n::pl() { $pl } else { $en }
    };
}

/// `format!` with a Polish and an English pattern (same arguments; implicit `{name}` captures work).
#[macro_export]
macro_rules! tf {
    ($pl:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::i18n::pl() { format!($pl $(, $arg)*) } else { format!($en $(, $arg)*) }
    };
}

//! Tooltip texts. Translations live in `i18n/<code>/tray.ftl`, one folder per
//! language; every folder is compiled in. Unknown languages and missing
//! messages fall back to English (`i18n/en/tray.ftl`), and `fl!` checks at
//! compile time that each message exists there.

use std::sync::LazyLock;

use i18n_embed::fluent::{fluent_language_loader, FluentLanguageLoader};
use i18n_embed::unic_langid::LanguageIdentifier;
use i18n_embed::LanguageLoader;
use i18n_embed_fl::fl;
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

/// All compiled-in languages.
static LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader = fluent_language_loader!();
    // Never panic over a translation: fall back to English alone. (The
    // translations_parse test catches this before a release.)
    if let Err(e) = loader.load_available_languages(&Localizations) {
        eprintln!("screenguard-tray: translations failed to load, using English: {e}");
        let _ = loader.load_fallback_language(&Localizations);
    }
    // No Unicode isolation marks around arguments: the text goes to the
    // desktop as-is.
    loader.set_use_isolating(false);
    loader
});

/// The loader for one language code like `pl`, falling back to English.
fn loader(lang: &str) -> FluentLanguageLoader {
    let ids: Vec<LanguageIdentifier> = lang.parse().into_iter().collect();
    LOADER.select_languages(&ids)
}

pub fn tooltip_remaining(lang: &str, time: &str) -> String {
    fl!(loader(lang), "tooltip-remaining", time = time)
}

pub fn tooltip_warning(lang: &str, time: &str) -> String {
    fl!(loader(lang), "tooltip-warning", time = time)
}

pub fn tooltip_locked(lang: &str) -> String {
    fl!(loader(lang), "tooltip-locked")
}

pub fn tooltip_unlimited(lang: &str) -> String {
    fl!(loader(lang), "tooltip-unlimited")
}

pub fn tooltip_unavailable(lang: &str) -> String {
    fl!(loader(lang), "tooltip-unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every language folder loads and every file parses cleanly. A broken
    /// translation would otherwise only show up as English at runtime.
    #[test]
    fn translations_parse() {
        assert!(LOADER.available_languages(&Localizations).unwrap().len() > 1);
        for file in Localizations::iter() {
            let data = Localizations::get(&file).unwrap().data;
            let src = std::str::from_utf8(&data).unwrap_or_else(|e| panic!("{file}: {e}"));
            if let Err((_, errors)) = fluent_syntax::parser::parse(src) {
                panic!("{file}: {errors:?}");
            }
        }
    }

    /// A profile language this build doesn't ship comes out in English.
    #[test]
    fn unknown_language_is_english() {
        for lang in ["he", "", "pt_BR", "x!"] {
            assert_eq!(tooltip_locked(lang), tooltip_locked("en"), "{lang:?}");
        }
    }
}

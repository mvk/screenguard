//! Notification texts. Translations live in `i18n/<code>/agent.ftl`, one folder
//! per language; every folder is compiled in. Unknown languages and missing
//! messages fall back to English (`i18n/en/agent.ftl`), and `fl!` checks at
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
        tracing::error!("translations failed to load, using English: {e}");
        let _ = loader.load_fallback_language(&Localizations);
    }
    // No Unicode isolation marks around arguments: the text goes to the
    // desktop as-is.
    loader.set_use_isolating(false);
    loader
});

/// The loader for one profile language like `pl`, falling back to English.
fn loader(lang: &str) -> FluentLanguageLoader {
    let ids: Vec<LanguageIdentifier> = lang.parse().into_iter().collect();
    LOADER.select_languages(&ids)
}

/// Appends the parent's reason, if any: "… (homework done)".
fn with_reason(base: String, reason: Option<&str>) -> String {
    match reason {
        Some(r) if !r.is_empty() => format!("{base} ({r})"),
        _ => base,
    }
}

pub fn notif_lock_title(lang: &str) -> String {
    fl!(loader(lang), "notif-lock-title")
}

/// Title of the courtesy notification before a parent's lock (#28) — it is not
/// about time running out.
pub fn notif_parent_lock_title(lang: &str) -> String {
    fl!(loader(lang), "notif-parent-lock-title")
}

pub fn notif_lock_body(lang: &str) -> String {
    fl!(loader(lang), "notif-lock-body")
}

pub fn notif_warning_title(lang: &str) -> String {
    fl!(loader(lang), "notif-warning-title")
}

pub fn notif_warning_body(lang: &str, remaining: i32) -> String {
    fl!(loader(lang), "notif-warning-body", remaining = remaining)
}

pub fn notif_schedule_title(lang: &str) -> String {
    fl!(loader(lang), "notif-schedule-title")
}

pub fn notif_schedule_updated(lang: &str) -> String {
    fl!(loader(lang), "notif-schedule-updated")
}

pub fn notif_added_body(lang: &str, delta: i32, remaining: i32, reason: Option<&str>) -> String {
    with_reason(fl!(loader(lang), "notif-added-body", delta = delta, remaining = remaining), reason)
}

pub fn notif_reduced_body(lang: &str, removed: i32, remaining: i32, reason: Option<&str>) -> String {
    with_reason(fl!(loader(lang), "notif-reduced-body", removed = removed, remaining = remaining), reason)
}

#[allow(dead_code)]
pub fn notif_message_title(lang: &str) -> String {
    fl!(loader(lang), "notif-message-title")
}

/// Name of an app group: predefined groups in the child's language unless the
/// parent renamed them.
pub fn group_name(builtin: Option<&str>, name: &str, lang: &str) -> String {
    match (builtin, name) {
        (Some("games"), "Games") => fl!(loader(lang), "group-games"),
        (Some("browsers"), "Web browsers") => fl!(loader(lang), "group-browsers"),
        _ => name.to_string(),
    }
}

/// "Games: 5 minutes left today"
pub fn notif_group_warning_body(lang: &str, remaining: i32) -> String {
    fl!(loader(lang), "notif-group-warning-body", remaining = remaining)
}

/// Title for app-group notifications: "Games: time is up"
pub fn notif_group_time_up_title(lang: &str, group: &str) -> String {
    fl!(loader(lang), "notif-group-time-up-title", group = group)
}

/// "Dota 2 will close in 10 seconds."
pub fn notif_app_closing_body(lang: &str, app: &str, secs: u64) -> String {
    fl!(loader(lang), "notif-app-closing-body", app = app, secs = secs)
}

/// Title when a group is blocked for the day: "Games: not allowed today"
pub fn notif_group_blocked_title(lang: &str, group: &str) -> String {
    fl!(loader(lang), "notif-group-blocked-title", group = group)
}

/// "Dota 2 was closed."
pub fn notif_app_closed_body(lang: &str, app: &str) -> String {
    fl!(loader(lang), "notif-app-closed-body", app = app)
}

/// "15 extra minutes today." (or fewer, when negative)
pub fn notif_group_extra_body(lang: &str, delta: i32) -> String {
    let n = delta.abs();
    if delta > 0 {
        fl!(loader(lang), "notif-group-extra-more", n = n)
    } else {
        fl!(loader(lang), "notif-group-extra-less", n = n)
    }
}

/// Title when an app needs a parent's approval: "Ask a parent"
pub fn notif_app_needs_approval_title(lang: &str) -> String {
    fl!(loader(lang), "notif-app-needs-approval-title")
}

/// "Your parent was asked whether you may use Dota 2."
pub fn notif_app_needs_approval_body(lang: &str, app: &str) -> String {
    fl!(loader(lang), "notif-app-needs-approval-body", app = app)
}

/// Title when a parent said no / the app isn't allowed: "Not allowed"
pub fn notif_app_denied_title(lang: &str) -> String {
    fl!(loader(lang), "notif-app-denied-title")
}

/// "You may use Dota 2 now."
pub fn notif_app_approved_body(lang: &str, app: &str) -> String {
    fl!(loader(lang), "notif-app-approved-body", app = app)
}

/// Title when a parent allowed an app: "Allowed"
pub fn notif_app_approved_title(lang: &str) -> String {
    fl!(loader(lang), "notif-app-approved-title")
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
            assert_eq!(notif_lock_title(lang), notif_lock_title("en"), "{lang:?}");
        }
    }
}

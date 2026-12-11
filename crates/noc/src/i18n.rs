//! User-facing TUI text: Fluent messages from `i18n/`, read with [`fl!`].

use std::sync::LazyLock;

use i18n_embed::fluent::{FluentLanguageLoader, fluent_language_loader};
use i18n_embed::unic_langid::LanguageIdentifier;
use i18n_embed::{DesktopLanguageRequester, LanguageLoader as _};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "i18n/"]
struct Localizations;

/// The loader behind [`fl!`]. Starts with the built-in English messages.
pub(crate) static LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader = fluent_language_loader!();
    if let Err(error) = loader.load_fallback_language(&Localizations) {
        tracing::error!(%error, "cannot load the built-in messages");
    }
    plain_arguments(&loader);
    loader
});

/// Fluent wraps arguments in Unicode bidi isolation marks, which a terminal shows as garbage,
/// and writes numbers as Rust does; they take the formats of the region instead, with the digits
/// after the separator that `NUMBER` asks for. These settings apply to loaded bundles only, so
/// they are renewed after every load.
fn plain_arguments(loader: &FluentLanguageLoader) {
    loader.set_use_isolating(false);
    loader.with_bundles_mut(|bundle| {
        bundle.set_formatter(Some(noc_locale::fluent));
        // It fails only where the functions are there already.
        let _ = bundle.add_builtins();
    });
}

/// Whether `language` is valid for `ui.language`: `auto`, or a language tag such as `en-US`.
pub(crate) fn is_valid_language(language: &str) -> bool {
    language == "auto" || language.parse::<LanguageIdentifier>().is_ok()
}

/// Selects the UI language, of the app and of the crates with text of their own; `auto`
/// follows the system locale. Languages without translations fall back to English. Call it
/// before the first message is shown.
pub(crate) fn select(language: &str) {
    let requested = requested(language);
    select_into(&LOADER, &requested);
    noc_viewer::select_language(&requested);
}

/// The language of the messages in use, such as `en-US`.
pub(crate) fn selected() -> String {
    LOADER.current_language().to_string()
}

/// The languages `ui.language` asks for, the most wanted first.
fn requested(language: &str) -> Vec<LanguageIdentifier> {
    if language == "auto" {
        DesktopLanguageRequester::requested_languages()
    } else {
        language.parse().into_iter().collect()
    }
}

fn select_into(loader: &FluentLanguageLoader, requested: &[LanguageIdentifier]) {
    match i18n_embed::select(loader, &Localizations, requested) {
        Ok(selected) => tracing::debug!(?requested, ?selected, "UI language"),
        Err(error) => tracing::warn!(%error, "cannot load the UI language"),
    }
    plain_arguments(loader);
}

/// A localized message, checked against the English messages at compile time:
/// `fl!("fkey-quit")`, or with arguments `fl!("list-failed", path = path, reason = reason)`.
macro_rules! fl {
    ($id:literal) => {
        i18n_embed_fl::fl!($crate::i18n::LOADER, $id)
    };
    ($id:literal, $($args:tt)*) => {
        i18n_embed_fl::fl!($crate::i18n::LOADER, $id, $($args)*)
    };
}
pub(crate) use fl;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages() {
        assert_eq!(fl!("fkey-quit"), "Quit");
    }

    #[test]
    fn percentages_have_a_tenth() {
        assert_eq!(fl!("job-percent", percent = 42.0), "42.0%");
        assert_eq!(fl!("job-percent", percent = 99.9), "99.9%");
        assert_eq!(fl!("job-percent", percent = 100.0), "100.0%");
    }

    #[test]
    fn arguments_have_no_isolation_marks() {
        assert_eq!(fl!("transfer-into-itself", path = "docs"), "It is in docs");
    }

    #[test]
    fn placeholders_start_in_lowercase() {
        let file = Localizations::get("en-US/noc.ftl").unwrap();
        let text = std::str::from_utf8(&file.data).unwrap();
        let ids: Vec<&str> = text
            .lines()
            .filter(|line| !line.starts_with(['#', ' ', '.']))
            .filter_map(|line| line.split_once('='))
            .map(|(id, _)| id.trim())
            .filter(|id| id.ends_with("-placeholder"))
            .collect();
        assert!(ids.contains(&"find-globs-placeholder"), "{ids:?}");
        for id in ids {
            let text = LOADER.get(id);
            assert!(!text.starts_with(char::is_uppercase), "{id} = {text}");
        }
    }

    #[test]
    fn validates_languages() {
        assert!(is_valid_language("auto"));
        assert!(is_valid_language("en-US"));
        assert!(is_valid_language("de"));
        assert!(!is_valid_language("not a tag"));
        assert!(!is_valid_language(""));
    }

    #[test]
    fn unknown_languages_fall_back_to_english() {
        for language in ["fr-FR", "en-US", "auto"] {
            let loader: FluentLanguageLoader = fluent_language_loader!();
            select_into(&loader, &requested(language));
            assert_eq!(
                i18n_embed_fl::fl!(loader, "fkey-quit"),
                "Quit",
                "{language}"
            );
        }
    }
}

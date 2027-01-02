//! Translating a message in the reading pane.
//!
//! The browser translates, block by block over the message it shows: by
//! default with Bergamot (Mozilla's engine of Firefox Translations, as
//! WebAssembly in the page) and Mozilla's language models, which this server
//! fetches from Mozilla on first use of a language pair, checks and keeps
//! for the browsers ([`models`]). No text of a message comes here then.
//!
//! With `TRANSLATE_URL` the administrator's LibreTranslate server translates
//! instead ([`libre`]): the browser sends the blocks here and this server
//! passes them on. Nothing translated is kept, and no text is logged.
//!
//! `TRANSLATE_ENABLED=false` turns translation off: no `translate`
//! capability, and the routes answer 404.

pub mod libre;
pub mod models;

use serde::Serialize;

use crate::config::AppConfig;

/// What translates on this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// Bergamot in the browser, with Mozilla's models through this server.
    Bergamot,
    /// The administrator's LibreTranslate server (`TRANSLATE_URL`).
    Libretranslate,
}

/// The engine of this configuration; None when translation is off.
pub fn engine(config: &AppConfig) -> Option<Engine> {
    if !config.translate_enabled {
        return None;
    }
    if config.translate_url.as_deref().is_some_and(|u| !u.trim().is_empty()) {
        Some(Engine::Libretranslate)
    } else {
        Some(Engine::Bergamot)
    }
}

/// At start: which engine, and a `TRANSLATE_URL` that cannot be used.
pub fn log_start(config: &AppConfig) {
    match engine(config) {
        None => tracing::info!("Translation off (TRANSLATE_ENABLED=false)"),
        Some(Engine::Bergamot) => tracing::info!("Translation: Bergamot in the browser, models from Mozilla on first use"),
        Some(Engine::Libretranslate) => match libre::Libre::for_config(config) {
            Ok(_) => tracing::info!("Translation: LibreTranslate (TRANSLATE_URL)"),
            Err(e) => tracing::warn!(error = %e, "Translation: TRANSLATE_URL cannot be used; translating fails until it is fixed"),
        },
    }
}

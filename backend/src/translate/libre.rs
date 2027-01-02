//! LibreTranslate (`TRANSLATE_URL`): the administrator's own server
//! translates instead of Bergamot in the browser.
//!
//! The text of a message a user translates goes to that server, and only
//! there; it is not kept or logged here (errors say what failed, never with
//! which text). The address is the administrator's, like the Office
//! converter's (`OFFICE_CONVERTER_URL`), so it may be on the LAN: a client
//! without the proxies of the environment and without redirects, as the
//! converter's, so only the configured server ever gets the text.
//!
//! API: `GET /languages` (`[{code, name, targets}]`) and `POST /translate`
//! (`{q: [..], source, target, format: "text"|"html", api_key?}` →
//! `{translatedText: [..]}`), see <https://libretranslate.com/docs/>.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::config::AppConfig;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// One request (a batch of a message's blocks) may take this long.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// How long the server's languages are used before they are asked again.
const LANGUAGES_TTL: Duration = Duration::from_secs(3600);
/// Largest answer read from the server.
const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;

/// Why a translation did not come back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibreError {
    /// `TRANSLATE_URL` is not an http(s) address.
    BadUrl,
    /// The server does not know this language or pair.
    Unsupported,
    /// The server could not be reached or answered with an error (what, not with which text).
    Failed(String),
}

impl std::fmt::Display for LibreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LibreError::BadUrl => write!(f, "TRANSLATE_URL is not an http(s) address"),
            LibreError::Unsupported => write!(f, "language not offered by the LibreTranslate server"),
            LibreError::Failed(e) => write!(f, "LibreTranslate: {e}"),
        }
    }
}

/// A language as the server lists it, with Rave's code.
#[derive(Debug, Clone, Deserialize)]
struct Language {
    code: String,
    #[serde(default)]
    targets: Vec<String>,
}

/// Text or HTML (the server keeps the markup of HTML).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Text,
    Html,
}

/// Rave's language code (Mozilla's, BCP 47) for LibreTranslate's: Chinese
/// is `zh` (simplified) and `zt` (traditional) in older versions,
/// `zh-Hans`/`zh-Hant` in newer ones; Norwegian is `nb` or `no`.
pub fn rave_code(libre: &str) -> String {
    match libre {
        "zh" => "zh-Hans".into(),
        "zt" => "zh-Hant".into(),
        "no" => "nb".into(),
        other => other.to_string(),
    }
}

/// The administrator's LibreTranslate server.
pub struct Libre {
    base: url::Url,
    key: Option<String>,
    http: reqwest::Client,
    /// The languages, with when they were asked.
    languages: tokio::sync::Mutex<Option<(Instant, Arc<Vec<Language>>)>>,
}

impl Libre {
    pub fn new(raw: &str, key: Option<String>) -> Result<Self, LibreError> {
        let mut base = url::Url::parse(raw.trim()).map_err(|_| LibreError::BadUrl)?;
        if !matches!(base.scheme(), "http" | "https") || base.host_str().is_none() {
            return Err(LibreError::BadUrl);
        }
        if !base.path().ends_with('/') {
            let path = format!("{}/", base.path());
            base.set_path(&path);
        }
        let http = reqwest::Client::builder()
            // Only the configured server ever gets a message's text.
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent(format!("Rave/{}", rave_core::version::server()))
            .build()
            .map_err(|e| LibreError::Failed(format!("HTTP client: {e}")))?;
        Ok(Libre { base, key: key.filter(|k| !k.trim().is_empty()), http, languages: tokio::sync::Mutex::new(None) })
    }

    /// The server of this configuration, one per `TRANSLATE_URL` for the
    /// process (the languages are kept with it).
    pub fn for_config(config: &AppConfig) -> Result<Arc<Libre>, LibreError> {
        /// (address, key) → its server.
        type Servers = HashMap<(String, Option<String>), Arc<Libre>>;
        static ALL: OnceLock<Mutex<Servers>> = OnceLock::new();
        let url = config.translate_url.clone().unwrap_or_default();
        let key = config.translate_api_key.clone();
        let mut all = ALL.get_or_init(Default::default).lock().map_err(|_| LibreError::Failed("lock".into()))?;
        if let Some(l) = all.get(&(url.clone(), key.clone())) {
            return Ok(Arc::clone(l));
        }
        let l = Arc::new(Libre::new(&url, key.clone())?);
        all.insert((url, key), Arc::clone(&l));
        Ok(l)
    }

    fn endpoint(&self, path: &str) -> Result<url::Url, LibreError> {
        self.base.join(path).map_err(|_| LibreError::BadUrl)
    }

    async fn read(res: reqwest::Response) -> Result<Vec<u8>, LibreError> {
        let status = res.status();
        let mut res = res;
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(|e| LibreError::Failed(describe(&e)))? {
            if body.len() + chunk.len() > MAX_ANSWER_BYTES {
                return Err(LibreError::Failed("answer too large".into()));
            }
            body.extend_from_slice(&chunk);
        }
        if status == reqwest::StatusCode::BAD_REQUEST {
            // LibreTranslate's answer to a language it does not have (its text is not passed on).
            return Err(LibreError::Unsupported);
        }
        if !status.is_success() {
            return Err(LibreError::Failed(format!("status {}", status.as_u16())));
        }
        Ok(body)
    }

    async fn languages(&self) -> Result<Arc<Vec<Language>>, LibreError> {
        let mut cached = self.languages.lock().await;
        if let Some((at, list)) = cached.as_ref()
            && at.elapsed() < LANGUAGES_TTL
        {
            return Ok(Arc::clone(list));
        }
        let res = self.http.get(self.endpoint("languages")?).send().await.map_err(|e| LibreError::Failed(describe(&e)))?;
        let body = Self::read(res).await?;
        let list: Vec<Language> = serde_json::from_slice(&body).map_err(|_| LibreError::Failed("languages not understood".into()))?;
        let list = Arc::new(list);
        *cached = Some((Instant::now(), Arc::clone(&list)));
        Ok(list)
    }

    /// The pairs the server translates, in Rave's codes (`auto` left out).
    pub async fn pairs(&self) -> Result<Vec<(String, String)>, LibreError> {
        let list = self.languages().await?;
        let mut pairs: Vec<(String, String)> = list
            .iter()
            .filter(|l| l.code != "auto")
            .flat_map(|l| {
                l.targets
                    .iter()
                    .filter(move |t| **t != l.code && t.as_str() != "auto")
                    .map(move |t| (rave_code(&l.code), rave_code(t)))
            })
            .collect();
        pairs.sort();
        pairs.dedup();
        Ok(pairs)
    }

    /// The server's code for Rave's.
    async fn code(&self, rave: &str) -> Result<String, LibreError> {
        let list = self.languages().await?;
        list.iter().find(|l| rave_code(&l.code) == rave).map(|l| l.code.clone()).ok_or(LibreError::Unsupported)
    }

    /// `texts` from `from` to `to`, in order.
    pub async fn translate(&self, from: &str, to: &str, format: Format, texts: &[String]) -> Result<Vec<String>, LibreError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let (source, target) = (self.code(from).await?, self.code(to).await?);
        #[derive(Serialize)]
        struct Request<'a> {
            q: &'a [String],
            source: &'a str,
            target: &'a str,
            format: Format,
            #[serde(skip_serializing_if = "Option::is_none")]
            api_key: Option<&'a str>,
        }
        #[derive(Deserialize)]
        struct Answer {
            #[serde(rename = "translatedText")]
            translated: Vec<String>,
        }
        let body = Request { q: texts, source: &source, target: &target, format, api_key: self.key.as_deref() };
        let res = self
            .http
            .post(self.endpoint("translate")?)
            .json(&body)
            .send()
            .await
            .map_err(|e| LibreError::Failed(describe(&e)))?;
        let answer: Answer =
            serde_json::from_slice(&Self::read(res).await?).map_err(|_| LibreError::Failed("answer not understood".into()))?;
        if answer.translated.len() != texts.len() {
            return Err(LibreError::Failed("answer has another number of texts".into()));
        }
        Ok(answer.translated)
    }
}

/// A reqwest error without its URL or body.
fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timeout".into()
    } else if e.is_connect() {
        "connect".into()
    } else if e.is_redirect() {
        "redirect".into()
    } else {
        "request failed".into()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::Json;
    use axum::routing::{get, post};
    use serde_json::{Value, json};

    use super::*;

    /// A fake LibreTranslate that upper-cases; what it was sent is kept.
    async fn server(status: u16) -> (String, Arc<Mutex<Vec<Value>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let s = Arc::clone(&seen);
        let app = axum::Router::new()
            .route(
                "/lt/languages",
                get(|| async {
                    Json(json!([
                        { "code": "en", "name": "English", "targets": ["en", "sv", "zh"] },
                        { "code": "sv", "name": "Swedish", "targets": ["en"] },
                        { "code": "zh", "name": "Chinese", "targets": ["en"] },
                    ]))
                }),
            )
            .route(
                "/lt/translate",
                post(move |Json(body): Json<Value>| {
                    let s = Arc::clone(&s);
                    async move {
                        s.lock().unwrap().push(body.clone());
                        let out: Vec<String> = body["q"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_uppercase()).collect();
                        (axum::http::StatusCode::from_u16(status).unwrap(), Json(json!({ "translatedText": out })))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}/lt"), seen)
    }

    #[tokio::test]
    async fn translates_through_the_server_with_its_codes_and_key() {
        let (url, seen) = server(200).await;
        let l = Libre::new(&url, Some("k1".into())).unwrap();
        let pairs = l.pairs().await.unwrap();
        assert_eq!(
            pairs,
            vec![("en".into(), "sv".into()), ("en".into(), "zh-Hans".into()), ("sv".into(), "en".into()), ("zh-Hans".into(), "en".into())]
        );
        let out = l.translate("zh-Hans", "en", Format::Html, &["<p>a <b>b</b></p>".into(), "c".into()]).await.unwrap();
        assert_eq!(out, vec!["<P>A <B>B</B></P>".to_string(), "C".into()]);
        let sent = seen.lock().unwrap()[0].clone();
        assert_eq!(sent["source"], "zh", "the server's code");
        assert_eq!(sent["format"], "html");
        assert_eq!(sent["api_key"], "k1");
        assert_eq!(l.translate("fi", "en", Format::Text, &["x".into()]).await.unwrap_err(), LibreError::Unsupported);
    }

    #[tokio::test]
    async fn errors_say_what_failed_without_the_text() {
        let (url, _) = server(500).await;
        let l = Libre::new(&url, None).unwrap();
        let e = l.translate("sv", "en", Format::Text, &["hemligt meddelande".into()]).await.unwrap_err();
        assert_eq!(e, LibreError::Failed("status 500".into()));
        assert!(!e.to_string().contains("hemligt"));
        assert_eq!(Libre::new("ftp://example.com", None).err(), Some(LibreError::BadUrl));
        assert_eq!(Libre::new("not a url", None).err(), Some(LibreError::BadUrl));
    }
}

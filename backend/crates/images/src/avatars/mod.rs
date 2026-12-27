//! Sender images ("avatars") for the message list, the conversation and the
//! reading pane. The browser asks `GET /api/avatars?emails=...` for the
//! addresses it shows; this server finds an image for each and keeps it on
//! disk, so the browser never contacts anyone else. Sources, first hit wins:
//!
//! 1. The user's own contact photo: looked up in the browser before asking
//!    here (the contacts' photos are the user's own data, no request leaves).
//! 2. BIMI ([`bimi`]): the logo a domain publishes in DNS, only for domains with
//!    an enforcing DMARC policy and never for freemail domains (anyone can
//!    send from those). The SVG is rebuilt from an allow-list ([`svg`]).
//! 3. Libravatar (federated through DNS SRV `_avatars-sec._tcp.<domain>`,
//!    at delivery only, on port 443), else Gravatar, else Libravatar's own
//!    server: SHA-256 of the address with `d=404`, so "no image" is a 404.
//! 4. The domain's icon (`/apple-touch-icon.png`, then `/favicon.ico`, on the
//!    address's domain and then its registrable domain), never for freemail;
//!    when neither has one, the icon their home pages declare
//!    (`<link rel="icon">`, [`site_icon`]).
//!
//! Lookups are made when new mail arrives ([`prefetch_senders`],
//! [`When::Delivery`]: the sender's own domain may be asked) and, for what is
//! not cached, when a row is shown ([`When::Display`]: only the registrable
//! domain and third parties, so a per-recipient subdomain or a domain's own
//! avatar server cannot use the lookup as a "mail viewed" beacon); see
//! [`plan`].
//!
//! Images are fetched with the image proxy's client (`crate::image_proxy`:
//! public addresses only, https on port 443 on every hop, no cookies or
//! Referer), at most [`MAX_IMAGE_BYTES`], and kept only as PNG, JPEG, GIF,
//! WebP (decided by their bytes, not the sender's Content-Type) or sanitised
//! SVG. Results are cached per user under the image cache, per [`Step`]
//! (BIMI and icons per domain, Gravatar per address): images for
//! [`POSITIVE_TTL`], "none" for [`NEGATIVE_TTL`] ([`RETRY_TTL`] when a lookup
//! failed rather than found nothing). How many lookups run, wait and are made
//! is limited ([`Limits`], [`AvatarService`]).
//!
//! Why an address got no image is logged at debug level, per source, with the
//! domain only (never the address; Gravatar lookups add the first characters
//! of the address's hash): `RUST_LOG=info,rave_images::avatars=debug`.

pub mod bimi;
pub mod site_icon;
pub mod svg;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::image_proxy::{FetchError, ImageProxy};

/// Largest image fetched for a sender.
pub const MAX_IMAGE_BYTES: usize = 256 * 1024;
/// An image found is used for this long before it is looked up again.
pub const POSITIVE_TTL: Duration = Duration::from_secs(30 * 24 * 3600);
/// "No image" is remembered for this long.
pub const NEGATIVE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
/// "No image" because a lookup failed (DNS timeout, server error): sooner.
pub const RETRY_TTL: Duration = Duration::from_secs(3600);
/// Image size asked for from Gravatar and Libravatar (2x the largest circle).
const AVATAR_PIXELS: u32 = 96;

/// Domains where anyone can have an address: no BIMI logo or site icon for
/// them (it would show the provider's logo for every one of its users).
/// Entries ending in `.` match the name under any public suffix
/// (`hotmail.` = hotmail.com, hotmail.co.uk, ...).
const FREEMAIL: &[&str] = &[
    "gmail.com", "googlemail.com", "outlook.", "hotmail.", "live.", "msn.com", "passport.com", "yahoo.",
    "ymail.com", "rocketmail.com", "icloud.com", "me.com", "mac.com", "proton.me", "protonmail.", "pm.me",
    "gmx.", "web.de", "mail.ru", "inbox.ru", "list.ru", "bk.ru", "yandex.", "ya.ru", "aol.", "aim.com",
    "zoho.com", "zohomail.", "mail.com", "email.com", "tutanota.", "tuta.", "tutamail.com", "fastmail.",
    "hey.com", "qq.com", "163.com", "126.com", "yeah.net", "sina.com", "naver.com", "daum.net", "hanmail.net",
    "seznam.cz", "o2.pl", "wp.pl", "interia.pl", "onet.pl", "libero.it", "virgilio.it", "tiscali.",
    "orange.fr", "wanadoo.fr", "free.fr", "laposte.net", "sfr.fr", "t-online.de", "freenet.de", "posteo.",
    "mailbox.org", "telia.com", "bredband.net", "spray.se", "comhem.se", "online.no", "rediffmail.com",
    "btinternet.com", "sky.com", "virginmedia.com", "comcast.net", "verizon.net", "att.net", "sbcglobal.net",
    "cox.net", "earthlink.net", "juno.com", "disroot.org", "riseup.net", "duck.com", "skiff.com",
];

/// Whether `domain` (lower-case) is a freemail domain or below one.
pub fn is_freemail(domain: &str) -> bool {
    let registrable = rave_mail::domain::registrable_domain(domain);
    let candidates = [Some(domain), registrable.as_deref()];
    candidates.into_iter().flatten().any(|d| {
        FREEMAIL.iter().any(|f| match f.strip_suffix('.') {
            // "hotmail." : the first label of the registrable domain.
            Some(name) => d.split('.').next() == Some(name) && Some(d) == registrable.as_deref(),
            None => d == *f,
        })
    })
}

/// The sources a user has chosen (Settings → Appearance → Sender images).
/// Contact photos are looked up by the browser and are not part of this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sources {
    pub bimi: bool,
    pub gravatar: bool,
    pub favicon: bool,
}

impl Sources {
    /// From the stored comma list (see `db::display_preferences::SENDER_IMAGE_SOURCES`).
    pub fn from_list(list: &str) -> Self {
        let has = |s: &str| list.split(',').any(|p| p.trim() == s);
        Self { bimi: has("bimi"), gravatar: has("gravatar"), favicon: has("favicon") }
    }

    pub fn any(&self) -> bool {
        self.bimi || self.gravatar || self.favicon
    }
}

/// The address as looked up: trimmed and lower-case, or None when it is not
/// a plain address with a usable domain.
pub fn normalize_email(email: &str) -> Option<String> {
    let email = email.trim().to_lowercase();
    if email.len() > 254 || email.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\') {
        return None;
    }
    let (local, domain) = email.rsplit_once('@')?;
    if local.is_empty() || local.contains('@') || !rave_mail::fetch::autoconfig::valid_domain(domain) {
        return None;
    }
    Some(email)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The hash Gravatar and Libravatar look addresses up by (SHA-256 of the
/// trimmed, lower-case address; both also take MD5, which is not needed).
pub fn avatar_hash(email: &str) -> String {
    hex(&Sha256::digest(email.trim().to_lowercase().as_bytes()))
}

/// Why a fetch gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    /// There is nothing there (404, not an image, too large, refused).
    Missing,
    /// The lookup failed (server error, DNS failure): try again sooner.
    Transient,
}

/// A request that gave nothing: whether to try again sooner, and why (for
/// the debug log: "HTTP 404 Not Found", "too large", "timed out: ...").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub miss: Miss,
    pub reason: String,
}

impl From<Miss> for Failure {
    fn from(miss: Miss) -> Self {
        let reason = match miss {
            Miss::Missing => "missing",
            Miss::Transient => "failed",
        };
        Self { miss, reason: reason.into() }
    }
}

/// The network as the lookups see it (a fake one in tests).
#[async_trait::async_trait]
pub trait Net: Send + Sync {
    async fn txt(&self, name: &str) -> Result<Vec<String>, Failure>;
    async fn srv(&self, name: &str) -> Option<(String, u16)>;
    async fn get(&self, url: &str) -> Result<(Vec<u8>, String), Failure>;
    /// One request for an HTML page (redirects given back, not followed).
    async fn page(&self, url: &url::Url) -> Result<site_icon::PageAnswer, Failure>;
}

/// The real network: DNS through the system resolver, HTTP through the image proxy's client.
struct LiveNet {
    proxy: Arc<ImageProxy>,
}

#[async_trait::async_trait]
impl Net for LiveNet {
    async fn txt(&self, name: &str) -> Result<Vec<String>, Failure> {
        rave_mail::fetch::autoconfig::srv::txt(name).await.map_err(|_| Failure {
            miss: Miss::Transient,
            reason: "DNS lookup failed (no answer, timeout or SERVFAIL)".into(),
        })
    }

    async fn srv(&self, name: &str) -> Option<(String, u16)> {
        rave_mail::fetch::autoconfig::srv::lookup(name).await
    }

    async fn get(&self, url: &str) -> Result<(Vec<u8>, String), Failure> {
        self.proxy.fetch_capped(url, MAX_IMAGE_BYTES, crate::image_proxy::Targets::Https443).await.map_err(failure_of)
    }

    async fn page(&self, url: &url::Url) -> Result<site_icon::PageAnswer, Failure> {
        self.proxy.fetch_page_once(url, site_icon::MAX_PAGE_BYTES).await.map_err(failure_of)
    }
}

/// A fetch error as a miss: server errors and rate limits are retried soon.
fn failure_of(e: FetchError) -> Failure {
    match e {
        FetchError::Failed(m) if m.starts_with("HTTP 5") || m.starts_with("HTTP 429") => Failure { miss: Miss::Transient, reason: m },
        FetchError::Failed(m) | FetchError::NotAllowed(m) => Failure { miss: Miss::Missing, reason: m },
    }
}

/// Where an image came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Bimi,
    Gravatar,
    Favicon,
}

impl Source {
    fn as_str(self) -> &'static str {
        match self {
            Source::Bimi => "bimi",
            Source::Gravatar => "gravatar",
            Source::Favicon => "favicon",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Image { bytes: Vec<u8>, content_type: &'static str, source: Source },
    /// Nothing found; `retry_soon` when a lookup failed on the way.
    Nothing { retry_soon: bool },
}

/// The content types served, and the only ones kept.
pub const SERVED_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp", "image/svg+xml"];

/// A raster image as it will be served: its type from its bytes (PNG, JPEG,
/// GIF, WebP), or the largest PNG inside an icon file. None otherwise.
pub fn accept_raster(bytes: Vec<u8>) -> Option<(Vec<u8>, &'static str)> {
    if bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }
    match crate::image_proxy::sniff_image_type(&bytes)? {
        t @ ("image/png" | "image/jpeg" | "image/gif" | "image/webp") => Some((bytes, t)),
        "image/x-icon" => png_from_ico(&bytes).map(|png| (png, "image/png")),
        _ => None,
    }
}

/// The largest PNG image in an ICO file (icons holding only BMP images are
/// not used: browsers would have to guess them).
fn png_from_ico(bytes: &[u8]) -> Option<Vec<u8>> {
    let count = u16::from_le_bytes([*bytes.get(4)?, *bytes.get(5)?]) as usize;
    let mut best: Option<(u32, &[u8])> = None;
    for i in 0..count.min(64) {
        let e = bytes.get(6 + i * 16..6 + i * 16 + 16)?;
        let width = if e[0] == 0 { 256 } else { u32::from(e[0]) };
        let size = u32::from_le_bytes([e[8], e[9], e[10], e[11]]) as usize;
        let offset = u32::from_le_bytes([e[12], e[13], e[14], e[15]]) as usize;
        let Some(data) = bytes.get(offset..offset.checked_add(size)?) else { continue };
        if data.starts_with(b"\x89PNG\r\n\x1a\n") && best.is_none_or(|(w, _)| width > w) {
            best = Some((width, data));
        }
    }
    best.map(|(_, d)| d.to_vec())
}

/// Debug log: a source gave no image for an address at `domain`, and why.
fn no_image(domain: &str, source: Source, reason: &str) {
    tracing::debug!(domain, source = source.as_str(), reason, "sender image: none from this source");
}

/// Debug log: a fetch for `source` gave nothing. `at` is where it was asked
/// (a host, or host and path; never anything with the address in it).
fn fetch_failed(domain: &str, source: Source, at: &str, f: &Failure) {
    tracing::debug!(
        domain,
        source = source.as_str(),
        at,
        reason = %f.reason,
        retry_soon = f.miss == Miss::Transient,
        "sender image: fetch failed"
    );
}

/// Debug log: a fetched file is not usable as an image (`accept_raster`).
fn not_an_image(domain: &str, source: Source, at: &str, len: usize, content_type: &str) {
    let reason = if len > MAX_IMAGE_BYTES { "too large" } else { "not a PNG, JPEG, GIF, WebP or PNG icon" };
    tracing::debug!(domain, source = source.as_str(), at, reason, content_type, bytes = len, "sender image: not used");
}

/// When a lookup is made; it decides which names may be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum When {
    /// New mail was synced: the sender's own domain (a subdomain too) and
    /// its Libravatar server may be asked, like the image proxy's prefetch.
    Delivery,
    /// A row with the sender is shown: only its registrable domain and
    /// third parties (Gravatar, Libravatar's public server) are asked, so a
    /// per-recipient subdomain or a domain's own avatar server cannot tell
    /// when the mail is looked at. What was found at delivery is used first.
    Display,
}

/// One source's lookup: the unit that is cached (per user) and shared
/// between concurrent lookups (over the server). BIMI and site icons depend
/// on the domain only, so every address of a domain shares them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The BIMI logo for mail from `own`, else its organisational domain
    /// `org`. `own` None: a subdomain of `org`, looked up through `org` only
    /// (its `sp=` policy and its record).
    Bimi { own: Option<String>, org: Option<String> },
    /// Gravatar/Libravatar for an address; `federated`: the domain whose
    /// Libravatar server (DNS SRV) is asked first, None for none.
    Gravatar { email: String, federated: Option<String> },
    /// The icon of one host (`/apple-touch-icon.png`, `/favicon.ico`, then
    /// what its home page declares).
    Favicon { host: String },
}

impl Step {
    /// What it is, as a string (the in-flight key; the cache key's input).
    fn id(&self) -> String {
        let or_dash = |s: &Option<String>| s.clone().unwrap_or_else(|| "-".into());
        match self {
            Step::Bimi { own, org } => format!("bimi\n{}\n{}", or_dash(own), or_dash(org)),
            Step::Gravatar { email, federated } => format!("gravatar\n{}\n{email}", or_dash(federated)),
            Step::Favicon { host } => format!("favicon\n{host}"),
        }
    }

    /// The cache key (file name) of its result.
    pub fn key(&self) -> String {
        hex(&Sha256::digest(format!("avatar-v2\n{}", self.id()).as_bytes()))
    }

    /// The domain it is about, for the debug log.
    fn domain(&self) -> &str {
        match self {
            Step::Bimi { own, org } => own.as_deref().or(org.as_deref()).unwrap_or(""),
            Step::Gravatar { email, .. } => email.rsplit_once('@').map_or("", |(_, d)| d),
            Step::Favicon { host } => host,
        }
    }
}

/// A step of an address's lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    pub step: Step,
    /// Used only when its result is cached (found at delivery); never asked now.
    pub cached_only: bool,
    /// When this step's result is cached (image or not), the next step is
    /// skipped: it is the same source asked another way.
    pub or_else: bool,
}

/// The steps for `email` (normalised) from `sources`, in order; the first
/// image wins.
///
/// - BIMI: the From domain, then its organisational domain (the BIMI draft's
///   order). At display time a subdomain's own result is used only when it
///   was found at delivery; otherwise the organisational domain is asked as
///   for a subdomain without records of its own.
/// - Gravatar: at delivery the domain's own Libravatar server (SRV) first;
///   at display time Gravatar and Libravatar's server only.
/// - Site icons: the host, then its registrable domain; at display time a
///   subdomain's icon only when it was found at delivery.
pub fn plan(email: &str, sources: Sources, when: When) -> Vec<Planned> {
    let Some((_, domain)) = email.rsplit_once('@') else { return Vec::new() };
    let freemail = is_freemail(domain);
    let org = rave_mail::domain::registrable_domain(domain).filter(|o| o != domain);
    let display = when == When::Display;
    let mut out = Vec::new();
    let mut push = |step, cached_only, or_else| out.push(Planned { step, cached_only, or_else });
    if sources.bimi {
        if freemail {
            if !display {
                no_image(domain, Source::Bimi, "freemail domain skipped");
            }
        } else {
            let full = Step::Bimi { own: Some(domain.to_string()), org: org.clone() };
            match &org {
                Some(o) if display => {
                    push(full, true, true);
                    push(Step::Bimi { own: None, org: Some(o.clone()) }, false, false);
                }
                _ => push(full, false, false),
            }
        }
    }
    if sources.gravatar {
        let federated = Step::Gravatar { email: email.to_string(), federated: Some(domain.to_string()) };
        if display {
            push(federated, true, true);
            push(Step::Gravatar { email: email.to_string(), federated: None }, false, false);
        } else {
            push(federated, false, false);
        }
    }
    if sources.favicon {
        if freemail {
            if !display {
                no_image(domain, Source::Favicon, "freemail domain skipped");
            }
        } else {
            push(Step::Favicon { host: domain.to_string() }, display && org.is_some(), false);
            if let Some(o) = &org {
                push(Step::Favicon { host: o.clone() }, false, false);
            }
        }
    }
    out
}

/// Look up an image for `email` (normalised) from `sources` as at delivery,
/// without any cache.
#[cfg(test)]
pub async fn resolve(net: &dyn Net, email: &str, sources: Sources) -> Resolved {
    let mut retry_soon = false;
    for p in plan(email, sources, When::Delivery) {
        match run_step(net, &p.step).await {
            found @ Resolved::Image { .. } => return found,
            Resolved::Nothing { retry_soon: r } => retry_soon |= r,
        }
    }
    let domain = email.rsplit_once('@').map_or("", |(_, d)| d);
    tracing::debug!(domain, retry_soon, "sender image: none found");
    Resolved::Nothing { retry_soon }
}

/// One step over the network.
pub async fn run_step(net: &dyn Net, step: &Step) -> Resolved {
    match step {
        Step::Bimi { own, org } => {
            let domain = step.domain();
            match bimi_logo(net, domain, own.as_deref(), org.as_deref()).await {
                Ok(Some(bytes)) => {
                    tracing::debug!(domain, source = "bimi", "sender image: found");
                    Resolved::Image { bytes, content_type: "image/svg+xml", source: Source::Bimi }
                }
                Ok(None) => Resolved::Nothing { retry_soon: false },
                Err(_) => Resolved::Nothing { retry_soon: true },
            }
        }
        Step::Gravatar { email, federated } => gravatar(net, email, federated.as_deref()).await,
        Step::Favicon { host } => site_icon_of(net, host).await,
    }
}

/// Gravatar, Libravatar: the domain's own Libravatar server when `federated`
/// announces one (on port 443 only: another port in the SRV record is not
/// used), else Gravatar, else Libravatar's server.
async fn gravatar(net: &dyn Net, email: &str, federated: Option<&str>) -> Resolved {
    let domain = email.rsplit_once('@').map_or("", |(_, d)| d);
    let hash = avatar_hash(email);
    // Enough to tell addresses apart in the log, not to look one up.
    let short = &hash[..8];
    let query = format!("s={AVATAR_PIXELS}&d=404");
    let own_server = match federated {
        Some(d) => net.srv(&format!("_avatars-sec._tcp.{d}")).await,
        None => None,
    };
    let urls = match own_server {
        Some((host, port)) if rave_mail::fetch::autoconfig::valid_domain(&host) => {
            if port != 443 {
                tracing::debug!(domain, source = "gravatar", port, "sender image: Libravatar server asked on 443, not its SRV port");
            }
            vec![format!("https://{host}/avatar/{hash}?{query}")]
        }
        _ => vec![
            format!("https://gravatar.com/avatar/{hash}?{query}"),
            format!("https://seccdn.libravatar.org/avatar/{hash}?{query}"),
        ],
    };
    let mut retry_soon = false;
    for url in urls {
        let host = url::Url::parse(&url).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
        match net.get(&url).await {
            Ok((bytes, ct)) => {
                let len = bytes.len();
                if let Some((bytes, content_type)) = accept_raster(bytes) {
                    tracing::debug!(domain, source = "gravatar", hash = short, at = %host, "sender image: found");
                    return Resolved::Image { bytes, content_type, source: Source::Gravatar };
                }
                tracing::debug!(
                    domain,
                    source = "gravatar",
                    hash = short,
                    at = %host,
                    reason = if len > MAX_IMAGE_BYTES { "too large" } else { "not a PNG, JPEG, GIF or WebP" },
                    content_type = %ct,
                    "sender image: not used"
                );
            }
            Err(f) => {
                // A 404 is Gravatar's (and Libravatar's) "no image for this address".
                tracing::debug!(
                    domain,
                    source = "gravatar",
                    hash = short,
                    at = %host,
                    reason = %f.reason,
                    retry_soon = f.miss == Miss::Transient,
                    "sender image: fetch failed"
                );
                if f.miss == Miss::Transient {
                    retry_soon = true;
                }
            }
        }
    }
    Resolved::Nothing { retry_soon }
}

/// A host's icon: `/apple-touch-icon.png`, `/favicon.ico`, then what its
/// home page declares.
async fn site_icon_of(net: &dyn Net, host: &str) -> Resolved {
    let mut retry_soon = false;
    let mut tried = Vec::new();
    for path in ["/apple-touch-icon.png", "/favicon.ico"] {
        let at = format!("{host}{path}");
        tried.push(format!("https://{at}"));
        match net.get(&format!("https://{at}")).await {
            Ok((bytes, ct)) => {
                let len = bytes.len();
                if let Some((bytes, content_type)) = accept_raster(bytes) {
                    tracing::debug!(domain = host, source = "favicon", at, "sender image: found");
                    return Resolved::Image { bytes, content_type, source: Source::Favicon };
                }
                not_an_image(host, Source::Favicon, &at, len, &ct);
            }
            Err(f) => {
                fetch_failed(host, Source::Favicon, &at, &f);
                if f.miss == Miss::Transient {
                    retry_soon = true;
                }
            }
        }
    }
    if let Some((bytes, content_type)) = site_icon::from_home_page(net, host, host, &tried, &mut retry_soon).await {
        return Resolved::Image { bytes, content_type, source: Source::Favicon };
    }
    Resolved::Nothing { retry_soon }
}

/// A TXT lookup for BIMI; a failure is logged (with the name asked) as a miss
/// to retry soon.
async fn bimi_txt(net: &dyn Net, domain: &str, name: &str) -> Result<Vec<String>, Miss> {
    net.txt(name).await.map_err(|f| {
        fetch_failed(domain, Source::Bimi, name, &f);
        Miss::Transient
    })
}

/// The BIMI logo for mail from `own` (else from a subdomain of `org`, asked
/// through `org` only), sanitised; `Err` when a lookup failed. Why there is
/// none is logged at debug level under `domain`.
async fn bimi_logo(net: &dyn Net, domain: &str, own: Option<&str>, org: Option<&str>) -> Result<Option<Vec<u8>>, Miss> {
    // DMARC: the domain's own record, else its organisational domain's (sp=).
    let own_dmarc = match own {
        Some(own) => bimi::dmarc_of(&bimi_txt(net, domain, &format!("_dmarc.{own}")).await?),
        None => None,
    };
    let (dmarc, subdomain) = match own_dmarc {
        Some(d) => (Some(d), false),
        None => match org {
            Some(org) => (bimi::dmarc_of(&bimi_txt(net, domain, &format!("_dmarc.{org}")).await?), true),
            None => (None, false),
        },
    };
    match dmarc {
        None => {
            no_image(domain, Source::Bimi, "no DMARC record");
            return Ok(None);
        }
        Some(d) if !d.enforcing(subdomain) => {
            let policy = if subdomain { d.sp.as_deref().unwrap_or(&d.p) } else { &d.p };
            let reason = format!("DMARC not enforcing (policy {policy}, pct {})", d.pct);
            no_image(domain, Source::Bimi, &reason);
            return Ok(None);
        }
        Some(_) => {}
    }
    let mut record = match own {
        Some(own) => bimi::bimi_of(&bimi_txt(net, domain, &format!("default._bimi.{own}")).await?),
        None => None,
    };
    if record.is_none()
        && let Some(org) = org
    {
        record = bimi::bimi_of(&bimi_txt(net, domain, &format!("default._bimi.{org}")).await?);
    }
    let url = match record {
        Some(bimi::Bimi::Logo(url)) => url,
        Some(bimi::Bimi::Declined) => {
            no_image(domain, Source::Bimi, "BIMI record declines a logo (empty l=)");
            return Ok(None);
        }
        None => {
            no_image(domain, Source::Bimi, "no BIMI record (or not a valid one)");
            return Ok(None);
        }
    };
    let at = url::Url::parse(&url).map(|u| format!("{}{}", u.host_str().unwrap_or(""), u.path())).unwrap_or_default();
    let (bytes, content_type) = match net.get(&url).await {
        Ok(found) => found,
        Err(f) => {
            fetch_failed(domain, Source::Bimi, &at, &f);
            return if f.miss == Miss::Transient { Err(Miss::Transient) } else { Ok(None) };
        }
    };
    if content_type != "image/svg+xml" {
        no_image(domain, Source::Bimi, &format!("logo has the wrong content type ({content_type}, not image/svg+xml)"));
        return Ok(None);
    }
    let logo = svg::sanitize(&bytes);
    if logo.is_none() {
        no_image(domain, Source::Bimi, "logo is not an SVG the sanitiser accepts");
    }
    Ok(logo)
}


/// What is remembered about one step's result (next to its image, if any).
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    /// When it was looked up (seconds since the epoch): the image URL's version.
    pub at: u64,
    /// How long it holds, in seconds.
    pub ttl: u64,
    /// The image's type, when there is one.
    pub ct: Option<String>,
    pub src: Option<String>,
}

impl Entry {
    pub fn fresh(&self, now: u64) -> bool {
        now < self.at.saturating_add(self.ttl)
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn is_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

async fn read_entry(dir: &Path, key: &str) -> Option<Entry> {
    let raw = tokio::fs::read(dir.join(format!("{key}.json"))).await.ok()?;
    serde_json::from_slice(&raw).ok()
}

async fn write_entry(dir: &Path, key: &str, entry: &Entry, image: Option<&[u8]>) {
    if tokio::fs::create_dir_all(dir).await.is_err() {
        return;
    }
    if let Some(bytes) = image {
        let tmp = dir.join(format!("{key}.img.tmp"));
        if tokio::fs::write(&tmp, bytes).await.is_err() || tokio::fs::rename(&tmp, dir.join(format!("{key}.img"))).await.is_err() {
            return;
        }
    }
    let Ok(json) = serde_json::to_vec(entry) else { return };
    let tmp = dir.join(format!("{key}.json.tmp"));
    if tokio::fs::write(&tmp, json).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, dir.join(format!("{key}.json"))).await;
    }
}

/// Shrink a user's sender image directory to 3/4 of `cap` bytes when it is
/// over `cap`, removing the entries written longest ago (image and record).
fn prune_to_cap(dir: &Path, cap: u64) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    // key -> (bytes, last written)
    let mut entries: HashMap<String, (u64, SystemTime)> = HashMap::new();
    for f in files.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        let Ok(meta) = f.metadata() else { continue };
        let stem = name.split('.').next().unwrap_or("").to_string();
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let e = entries.entry(stem).or_insert((0, UNIX_EPOCH));
        e.0 += meta.len();
        e.1 = e.1.max(modified);
    }
    let mut total: u64 = entries.values().map(|(n, _)| n).sum();
    if total <= cap {
        return;
    }
    let mut oldest_first: Vec<(String, u64, SystemTime)> = entries.into_iter().map(|(k, (n, t))| (k, n, t)).collect();
    oldest_first.sort_by_key(|(_, _, t)| *t);
    let target = cap / 4 * 3;
    let mut removed = 0;
    for (key, bytes, _) in oldest_first {
        if total <= target {
            break;
        }
        for ext in ["json", "img", "json.tmp", "img.tmp"] {
            let _ = std::fs::remove_file(dir.join(format!("{key}.{ext}")));
        }
        total = total.saturating_sub(bytes);
        removed += 1;
    }
    tracing::debug!(removed, bytes = total, "sender image cache pruned to its size cap");
}

/// The entry to remember for a lookup's result.
pub fn entry_for(resolved: &Resolved, now: u64) -> Entry {
    match resolved {
        Resolved::Image { content_type, source, .. } => Entry {
            at: now,
            ttl: POSITIVE_TTL.as_secs(),
            ct: Some((*content_type).to_string()),
            src: Some(source.as_str().to_string()),
        },
        Resolved::Nothing { retry_soon } => Entry {
            at: now,
            ttl: if *retry_soon { RETRY_TTL } else { NEGATIVE_TTL }.as_secs(),
            ct: None,
            src: None,
        },
    }
}

/// The answer for one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The image's key and version.
    Image { key: String, version: u64 },
    /// No image (remembered).
    Nothing,
    /// Not looked up now (busy, or the user's lookups for this hour are
    /// used up); nothing is remembered, so the next view asks again.
    Later,
}

/// How many lookups may run, wait and be made (see [`AvatarService`]).
#[derive(Debug, Clone)]
pub struct Limits {
    /// Lookups running at once over the whole server.
    pub slots: usize,
    /// Of those, at most this many for one user.
    pub user_slots: usize,
    /// How long a lookup for a row shown waits for a slot before the answer
    /// is "later".
    pub display_wait: Duration,
    /// The same for a lookup of new mail's senders (in the background).
    pub delivery_wait: Duration,
    /// Longest time one step may take over the network.
    pub lookup_timeout: Duration,
    /// Steps not in the cache one user may start per hour, for rows shown
    /// and for new mail each.
    pub per_hour: u32,
    /// Size of a user's sender image cache; past it the oldest entries go.
    pub cache_bytes: u64,
    /// Results written per user between two checks of that size.
    pub prune_every: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            slots: 6,
            user_slots: 2,
            display_wait: Duration::from_secs(3),
            delivery_wait: Duration::from_secs(120),
            lookup_timeout: Duration::from_secs(12),
            per_hour: 2000,
            cache_bytes: 32 * 1024 * 1024,
            prune_every: 50,
        }
    }
}

/// A step's result as shared between the lookups waiting for it.
#[derive(Debug, Clone)]
enum Outcome {
    /// Looked up at `at` (seconds since the epoch).
    Done(Resolved, u64),
    /// Not looked up (no slot in time).
    Later,
}

type SharedOutcome = futures::future::Shared<futures::future::BoxFuture<'static, Outcome>>;

/// Sender image lookups and their cache.
///
/// - Results are cached per user and per step ([`Step`]): BIMI and site
///   icons per domain (one image for every address of the domain), Gravatar
///   per address.
/// - A step already running (for any user) is joined rather than asked again,
///   so the addresses of one domain cause one lookup.
/// - A step not cached takes a slot ([`Limits::slots`], [`Limits::user_slots`]
///   per user); one that cannot have a slot within the wait, or whose user
///   has started [`Limits::per_hour`] steps in the last hour, answers
///   [`Answer::Later`] and is not remembered.
pub struct AvatarService {
    proxy: Arc<ImageProxy>,
    net: Arc<dyn Net>,
    limits: Limits,
    slots: Arc<Semaphore>,
    user_slots: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// (user, when) -> (start of the hour, steps started in it).
    budget: Mutex<HashMap<(String, When), (Instant, u32)>>,
    /// Step id -> (the user who started it, its result).
    inflight: Mutex<HashMap<String, (String, SharedOutcome)>>,
    /// Results written per user since the last size check.
    writes: Mutex<HashMap<String, u32>>,
}

static GLOBAL: OnceLock<Arc<AvatarService>> = OnceLock::new();

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SERVICE: std::cell::Cell<Option<&'static Arc<AvatarService>>> = const { std::cell::Cell::new(None) };
}

/// Make the service available to the routes (AVATARS_ENABLED).
pub fn install(service: Arc<AvatarService>) {
    let _ = GLOBAL.set(service);
}

/// Tests: a service for the calling thread only.
#[cfg(any(test, feature = "test-support"))]
pub fn install_for_this_thread(service: Arc<AvatarService>) {
    let leaked: &'static Arc<AvatarService> = Box::leak(Box::new(service));
    TEST_SERVICE.with(|c| c.set(Some(leaked)));
}

/// The service, when sender images are on.
pub fn global() -> Option<&'static Arc<AvatarService>> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(s) = TEST_SERVICE.with(std::cell::Cell::get) {
        return Some(s);
    }
    GLOBAL.get()
}

/// Senders of new mail looked up at most per sync of a folder.
const MAX_PREFETCH: usize = 50;

/// New mail arrived for `user_hash`: look its senders' images up now, in the
/// background, when sender images are on and the user uses a source the
/// server asks. `senders`: (From address, date) of each new message; only
/// mail from the last IMAGE_PREFETCH_DAYS counts (not old mail that was
/// imported or first synced). The rows shown later find them in the cache.
pub async fn prefetch_senders(db_pool_manager: &rave_db::pool::DbPoolManager, user_hash: &str, senders: Vec<(String, i64)>) -> Option<tokio::task::JoinHandle<()>> {
    let service = global()?;
    let oldest = i64::try_from(now_secs()).unwrap_or(i64::MAX) - i64::from(service.proxy.prefetch_days) * 24 * 3600;
    let recent: Vec<String> = senders.into_iter().filter(|(_, date)| *date > 0 && *date >= oldest).map(|(a, _)| a).collect();
    if recent.is_empty() {
        return None;
    }
    let list = rave_db::pool::with_user_db(db_pool_manager, user_hash, rave_db::display_preferences::sender_images).await.ok()?;
    Some(service.prefetch(user_hash, recent, Sources::from_list(&list)))
}

/// Lock a mutex, also after a panic elsewhere (the maps stay usable).
fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl AvatarService {
    pub fn new(proxy: Arc<ImageProxy>) -> Self {
        let net = Arc::new(LiveNet { proxy: Arc::clone(&proxy) });
        Self::with_net(proxy, net)
    }

    pub fn with_net(proxy: Arc<ImageProxy>, net: Arc<dyn Net>) -> Self {
        Self::with_limits(proxy, net, Limits::default())
    }

    pub fn with_limits(proxy: Arc<ImageProxy>, net: Arc<dyn Net>, limits: Limits) -> Self {
        Self {
            proxy,
            net,
            slots: Arc::new(Semaphore::new(limits.slots)),
            limits,
            user_slots: Mutex::default(),
            budget: Mutex::default(),
            inflight: Mutex::default(),
            writes: Mutex::default(),
        }
    }

    fn dir(&self, user_hash: &str) -> Option<PathBuf> {
        self.proxy.avatar_dir(user_hash)
    }

    fn wait(&self, when: When) -> Duration {
        match when {
            When::Display => self.limits.display_wait,
            When::Delivery => self.limits.delivery_wait,
        }
    }

    /// Look `senders` up as new mail's (see [`When::Delivery`]), in the background.
    pub fn prefetch(self: &Arc<Self>, user_hash: &str, senders: Vec<String>, sources: Sources) -> tokio::task::JoinHandle<()> {
        let this = Arc::clone(self);
        let user_hash = user_hash.to_string();
        tokio::spawn(async move {
            if !sources.any() {
                return;
            }
            let mut seen = std::collections::HashSet::new();
            let emails = senders.iter().filter_map(|s| normalize_email(s)).filter(|e| seen.insert(e.clone()));
            for email in emails.take(MAX_PREFETCH) {
                this.lookup(&user_hash, &email, sources, When::Delivery).await;
            }
        })
    }

    /// The image for `email` (normalised), from the cache or looked up now.
    pub async fn lookup(self: &Arc<Self>, user_hash: &str, email: &str, sources: Sources, when: When) -> Answer {
        let Some(dir) = self.dir(user_hash) else { return Answer::Nothing };
        let now = now_secs();
        let mut skip_next = false;
        for p in plan(email, sources, when) {
            if std::mem::take(&mut skip_next) {
                continue;
            }
            let key = p.step.key();
            if let Some(entry) = read_entry(&dir, &key).await
                && entry.fresh(now)
            {
                if entry.ct.is_some() {
                    return Answer::Image { key, version: entry.at };
                }
                skip_next = p.or_else;
                continue;
            }
            if p.cached_only {
                continue;
            }
            match self.step(user_hash, &dir, p.step, when).await {
                Outcome::Done(Resolved::Image { .. }, at) => return Answer::Image { key, version: at },
                Outcome::Done(Resolved::Nothing { .. }, _) => {}
                Outcome::Later => return Answer::Later,
            }
        }
        Answer::Nothing
    }

    /// One step not in the cache: joined when it is running, else started
    /// (within the user's budget). The result is written to the user's cache.
    async fn step(self: &Arc<Self>, user_hash: &str, dir: &Path, step: Step, when: When) -> Outcome {
        let id = step.id();
        let key = step.key();
        let domain = step.domain().to_string();
        let joined = locked(&self.inflight).get(&id).cloned();
        let (leader, shared) = match joined {
            Some(running) => running,
            None => {
                if !self.take_budget(user_hash, when) {
                    tracing::debug!(domain, when = ?when, "sender image: hourly lookups used up, later");
                    return Outcome::Later;
                }
                let shared = self.start(user_hash, dir.to_path_buf(), step, when);
                let mut inflight = locked(&self.inflight);
                // Started meanwhile by another lookup: join that one (ours runs to no harm).
                inflight.entry(id).or_insert_with(|| (user_hash.to_string(), shared)).clone()
            }
        };
        let limit = self.wait(when) + self.limits.lookup_timeout;
        let outcome = tokio::time::timeout(limit, shared).await.unwrap_or(Outcome::Later);
        if let (Outcome::Done(resolved, at), false) = (&outcome, leader == user_hash) {
            // Started for another user: remember it for this one too.
            self.remember(user_hash, dir, &key, resolved, *at).await;
        }
        if matches!(outcome, Outcome::Later) {
            tracing::debug!(domain, when = ?when, "sender image: no slot in time, later");
        }
        outcome
    }

    /// Start a step in its own task (it finishes even when no one waits any
    /// more), writing its result to `user_hash`'s cache.
    fn start(self: &Arc<Self>, user_hash: &str, dir: PathBuf, step: Step, when: When) -> SharedOutcome {
        let this = Arc::clone(self);
        let user = user_hash.to_string();
        let task = tokio::spawn(async move {
            let id = step.id();
            let outcome = this.run(&user, &step, when).await;
            if let Outcome::Done(resolved, at) = &outcome {
                this.remember(&user, &dir, &step.key(), resolved, *at).await;
            }
            locked(&this.inflight).remove(&id);
            outcome
        });
        use futures::FutureExt;
        async move { task.await.unwrap_or(Outcome::Later) }.boxed().shared()
    }

    /// Take the slots (in time) and ask the network.
    async fn run(&self, user_hash: &str, step: &Step, when: When) -> Outcome {
        let mine = Arc::clone(locked(&self.user_slots).entry(user_hash.to_string()).or_insert_with(|| Arc::new(Semaphore::new(self.limits.user_slots))));
        let slots = Arc::clone(&self.slots);
        let permits = tokio::time::timeout(self.wait(when), async move {
            let a = mine.acquire_owned().await.ok()?;
            let b = slots.acquire_owned().await.ok()?;
            Some((a, b))
        })
        .await;
        let Ok(Some(_permits)) = permits else { return Outcome::Later };
        let now = now_secs();
        let resolved = tokio::time::timeout(self.limits.lookup_timeout, run_step(self.net.as_ref(), step)).await.unwrap_or_else(|_| {
            tracing::debug!(domain = step.domain(), reason = "timeout", secs = self.limits.lookup_timeout.as_secs(), "sender image: lookup timed out");
            Resolved::Nothing { retry_soon: true }
        });
        Outcome::Done(resolved, now)
    }

    /// Count a step against the user's hourly budget; false when it is used up.
    fn take_budget(&self, user_hash: &str, when: When) -> bool {
        let mut budget = locked(&self.budget);
        let (start, used) = budget.entry((user_hash.to_string(), when)).or_insert((Instant::now(), 0));
        if start.elapsed() >= Duration::from_secs(3600) {
            *start = Instant::now();
            *used = 0;
        }
        if *used >= self.limits.per_hour {
            return false;
        }
        *used += 1;
        true
    }

    /// Write a result to the user's cache, and keep the cache within its size.
    async fn remember(&self, user_hash: &str, dir: &Path, key: &str, resolved: &Resolved, at: u64) {
        let image = match resolved {
            Resolved::Image { bytes, .. } => Some(bytes.as_slice()),
            Resolved::Nothing { .. } => None,
        };
        write_entry(dir, key, &entry_for(resolved, at), image).await;
        let due = {
            let mut writes = locked(&self.writes);
            let n = writes.entry(user_hash.to_string()).or_insert(0);
            *n += 1;
            if *n >= self.limits.prune_every {
                *n = 0;
                true
            } else {
                false
            }
        };
        if due {
            let (dir, cap) = (dir.to_path_buf(), self.limits.cache_bytes);
            let _ = tokio::task::spawn_blocking(move || prune_to_cap(&dir, cap)).await;
        }
    }

    /// A cached image by its key: its bytes and type.
    pub async fn image(&self, user_hash: &str, key: &str) -> Option<(Vec<u8>, &'static str)> {
        if !is_key(key) {
            return None;
        }
        let dir = self.dir(user_hash)?;
        let entry = read_entry(&dir, key).await?;
        let ct = SERVED_TYPES.iter().copied().find(|t| Some(*t) == entry.ct.as_deref())?;
        let bytes = tokio::fs::read(dir.join(format!("{key}.img"))).await.ok()?;
        Some((bytes, ct))
    }
}

/// Fakes for tests, here and in the server (`test-support`): a network of
/// fixed answers and a service on it.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// A network of fixed answers; records every request.
    #[derive(Default)]
    pub struct FakeNet {
        pub txt: HashMap<String, Result<Vec<String>, Miss>>,
        pub srv: HashMap<String, (String, u16)>,
        pub http: HashMap<String, Result<(Vec<u8>, String), Miss>>,
        pub pages: HashMap<String, Result<site_icon::PageAnswer, Miss>>,
        pub asked: Mutex<Vec<String>>,
        /// Requests whose name or URL holds the text answer after the delay.
        pub slow: Vec<(String, Duration)>,
    }

    impl FakeNet {
        pub fn txt(mut self, name: &str, records: &[&str]) -> Self {
            self.txt.insert(name.into(), Ok(records.iter().map(|r| r.to_string()).collect()));
            self
        }
        pub fn http(mut self, url: &str, bytes: &[u8], ct: &str) -> Self {
            self.http.insert(url.into(), Ok((bytes.to_vec(), ct.into())));
            self
        }
        pub fn http_miss(mut self, url: &str, miss: Miss) -> Self {
            self.http.insert(url.into(), Err(miss));
            self
        }
        pub fn page(mut self, url: &str, html: &str) -> Self {
            self.pages.insert(url.into(), Ok(site_icon::PageAnswer::Html(html.as_bytes().to_vec())));
            self
        }
        pub fn redirect(mut self, url: &str, to: &str) -> Self {
            self.pages.insert(url.into(), Ok(site_icon::PageAnswer::Redirect(url::Url::parse(to).unwrap())));
            self
        }
        pub fn slow(mut self, text: &str, delay: Duration) -> Self {
            self.slow.push((text.into(), delay));
            self
        }
        pub fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
        async fn ask(&self, what: String) {
            let delay = self.slow.iter().find(|(t, _)| what.contains(t.as_str())).map(|(_, d)| *d);
            self.asked.lock().unwrap().push(what);
            if let Some(d) = delay {
                tokio::time::sleep(d).await;
            }
        }
    }

    #[async_trait::async_trait]
    impl Net for FakeNet {
        async fn txt(&self, name: &str) -> Result<Vec<String>, Failure> {
            self.ask(format!("txt {name}")).await;
            self.txt.get(name).cloned().unwrap_or(Ok(Vec::new())).map_err(Failure::from)
        }
        async fn srv(&self, name: &str) -> Option<(String, u16)> {
            self.ask(format!("srv {name}")).await;
            self.srv.get(name).cloned()
        }
        async fn get(&self, url: &str) -> Result<(Vec<u8>, String), Failure> {
            self.ask(url.to_string()).await;
            self.http.get(url).cloned().unwrap_or(Err(Miss::Missing)).map_err(Failure::from)
        }
        async fn page(&self, url: &url::Url) -> Result<site_icon::PageAnswer, Failure> {
            self.ask(format!("page {url}")).await;
            self.pages.get(url.as_str()).cloned().unwrap_or(Err(Miss::Missing)).map_err(Failure::from)
        }
    }

    pub const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    pub const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#c00"/></svg>"##;

    pub fn service(data_dir: &str, net: FakeNet) -> Arc<AvatarService> {
        service_with(data_dir, Arc::new(net), Limits::default())
    }

    pub fn service_with(data_dir: &str, net: Arc<FakeNet>, limits: Limits) -> Arc<AvatarService> {
        let proxy = Arc::new(ImageProxy::new(data_dir, 14).unwrap());
        Arc::new(AvatarService::with_limits(proxy, net, limits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::test_support::*;

    const ALL: Sources = Sources { bimi: true, gravatar: true, favicon: true };

    fn bimi_net() -> FakeNet {
        FakeNet::default()
            .txt("_dmarc.shop.example", &["v=DMARC1; p=reject"])
            .txt("default._bimi.shop.example", &["v=BIMI1; l=https://cdn.shop.example/logo.svg"])
            .http("https://cdn.shop.example/logo.svg", LOGO.as_bytes(), "image/svg+xml")
    }

    #[test]
    fn freemail_domains() {
        for d in ["gmail.com", "hotmail.com", "hotmail.co.uk", "live.se", "yahoo.co.jp", "gmx.de", "proton.me", "yandex.ru", "icloud.com", "web.de", "mail.ru"] {
            assert!(is_freemail(d), "{d}");
        }
        for d in ["example.com", "shop.example", "github.com", "news.hotmailer.com", "liverpool.ac.uk", "mail.example.com"] {
            assert!(!is_freemail(d), "{d}");
        }
        assert!(is_freemail("eu.gmail.com"), "below a freemail domain");
    }

    #[test]
    fn hashing_and_normalising() {
        // SHA-256 of "myemailaddress@example.com", Gravatar's documented example.
        let expected = "84059b07d4be67b806386c0aad8070a23f18836bbaae342275dc0a83414c32ee";
        assert_eq!(avatar_hash(" MyEmailAddress@example.com "), expected);
        assert_eq!(normalize_email(" Anna@Example.COM ").as_deref(), Some("anna@example.com"));
        for bad in ["", "anna", "@example.com", "anna@", "anna@localhost", "anna@127.0.0.1", "a b@example.com", "a@b@example.com", "a@exa/mple.com"] {
            assert_eq!(normalize_email(bad), None, "{bad}");
        }
        assert_eq!(normalize_email(&format!("{}@example.com", "a".repeat(250))), None, "too long");
    }

    #[test]
    fn raster_images_by_their_bytes() {
        assert_eq!(accept_raster(PNG.to_vec()).map(|r| r.1), Some("image/png"));
        assert_eq!(accept_raster(vec![0xFF, 0xD8, 0xFF, 0xE0]).map(|r| r.1), Some("image/jpeg"));
        assert_eq!(accept_raster(b"GIF89a....".to_vec()).map(|r| r.1), Some("image/gif"));
        assert_eq!(accept_raster(b"RIFF\0\0\0\0WEBPVP8 ".to_vec()).map(|r| r.1), Some("image/webp"));
        assert_eq!(accept_raster(LOGO.as_bytes().to_vec()), None, "SVG only from BIMI, sanitised");
        assert_eq!(accept_raster(b"<html>".to_vec()), None);
        assert_eq!(accept_raster(b"BM\0\0\0\0\0\0\0\0\0\0\0\0\0\0".to_vec()), None, "BMP");
        let mut big = PNG.to_vec();
        big.resize(MAX_IMAGE_BYTES + 1, 0);
        assert_eq!(accept_raster(big), None, "too large");
    }

    #[test]
    fn icons_give_their_largest_png() {
        let small = [PNG, b"small"].concat();
        let large = [PNG, b"large!"].concat();
        let mut ico = vec![0, 0, 1, 0, 3, 0];
        let header = 6 + 3 * 16;
        let bmp = b"\x28\0\0\0bmpdata".to_vec();
        let parts: [(u8, &[u8]); 3] = [(16, &small), (0, &large), (48, &bmp)];
        let mut offset = header;
        for (w, data) in parts {
            ico.extend_from_slice(&[w, w, 0, 0, 1, 0, 32, 0]);
            ico.extend_from_slice(&(data.len() as u32).to_le_bytes());
            ico.extend_from_slice(&(offset as u32).to_le_bytes());
            offset += data.len();
        }
        for (_, data) in parts {
            ico.extend_from_slice(data);
        }
        assert_eq!(accept_raster(ico), Some((large, "image/png")));
        // Only BMP inside: not used.
        let mut bmp_only = vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 1, 0, 32, 0];
        bmp_only.extend_from_slice(&(bmp.len() as u32).to_le_bytes());
        bmp_only.extend_from_slice(&22u32.to_le_bytes());
        bmp_only.extend_from_slice(&bmp);
        assert_eq!(accept_raster(bmp_only), None);
    }

    #[tokio::test]
    async fn bimi_logo_for_an_enforcing_domain() {
        let net = bimi_net();
        match resolve(&net, "news@shop.example", ALL).await {
            Resolved::Image { bytes, content_type, source } => {
                assert_eq!((content_type, source), ("image/svg+xml", Source::Bimi));
                assert!(String::from_utf8(bytes).unwrap().contains(r##"fill="#c00""##));
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn no_bimi_without_an_enforcing_policy() {
        for policy in ["v=DMARC1; p=none", "v=DMARC1; p=reject; pct=20"] {
            let net = bimi_net().txt("_dmarc.shop.example", &[policy]);
            let only_bimi = Sources { bimi: true, ..Default::default() };
            assert_eq!(resolve(&net, "news@shop.example", only_bimi).await, Resolved::Nothing { retry_soon: false }, "{policy}");
            assert!(!net.asked().iter().any(|a| a.contains("_bimi")), "BIMI is not even looked up");
        }
    }

    #[tokio::test]
    async fn bimi_for_a_subdomain_uses_the_organisational_policy_and_record() {
        let net = FakeNet::default()
            .txt("_dmarc.shop.example.com", &[])
            .txt("_dmarc.example.com", &["v=DMARC1; p=none; sp=quarantine"])
            .txt("default._bimi.example.com", &["v=BIMI1; l=https://example.com/b.svg"])
            .http("https://example.com/b.svg", LOGO.as_bytes(), "image/svg+xml");
        let r = resolve(&net, "a@shop.example.com", Sources { bimi: true, ..Default::default() }).await;
        assert!(matches!(r, Resolved::Image { source: Source::Bimi, .. }), "{r:?}");
    }

    #[tokio::test]
    async fn bimi_refuses_freemail_wrong_types_and_bad_svg() {
        let only_bimi = Sources { bimi: true, ..Default::default() };
        let net = FakeNet::default()
            .txt("_dmarc.gmail.com", &["v=DMARC1; p=reject"])
            .txt("default._bimi.gmail.com", &["v=BIMI1; l=https://g.example/logo.svg"]);
        assert_eq!(resolve(&net, "anna@gmail.com", only_bimi).await, Resolved::Nothing { retry_soon: false });
        assert!(net.asked().is_empty(), "nothing asked for freemail: {:?}", net.asked());

        let png_logo = bimi_net().http("https://cdn.shop.example/logo.svg", PNG, "image/png");
        assert_eq!(resolve(&png_logo, "a@shop.example", only_bimi).await, Resolved::Nothing { retry_soon: false });
        let html = bimi_net().http("https://cdn.shop.example/logo.svg", b"<html></html>", "image/svg+xml");
        assert_eq!(resolve(&html, "a@shop.example", only_bimi).await, Resolved::Nothing { retry_soon: false });
    }

    #[tokio::test]
    async fn dns_failures_are_retried_soon() {
        let mut net = bimi_net();
        net.txt.insert("_dmarc.shop.example".into(), Err(Miss::Transient));
        let r = resolve(&net, "a@shop.example", Sources { bimi: true, ..Default::default() }).await;
        assert_eq!(r, Resolved::Nothing { retry_soon: true });
        assert_eq!(entry_for(&r, 1000).ttl, RETRY_TTL.as_secs());
    }

    #[tokio::test]
    async fn gravatar_then_libravatar_then_favicon() {
        let hash = avatar_hash("bo@example.org");
        let gravatar = format!("https://gravatar.com/avatar/{hash}?s=96&d=404");
        let libravatar = format!("https://seccdn.libravatar.org/avatar/{hash}?s=96&d=404");
        let sources = Sources { gravatar: true, favicon: true, ..Default::default() };

        let net = FakeNet::default().http(&gravatar, PNG, "image/png");
        assert!(matches!(resolve(&net, "bo@example.org", sources).await, Resolved::Image { source: Source::Gravatar, .. }));

        let net = FakeNet::default().http_miss(&gravatar, Miss::Missing).http(&libravatar, &[0xFF, 0xD8, 0xFF, 0xE0], "image/jpeg");
        assert!(matches!(resolve(&net, "bo@example.org", sources).await, Resolved::Image { content_type: "image/jpeg", .. }));

        // Gravatar says a PNG but sends HTML: not used.
        let net = FakeNet::default().http(&gravatar, b"<html>", "image/png").http("https://example.org/favicon.ico", PNG, "image/x-icon");
        let r = resolve(&net, "bo@example.org", sources).await;
        assert!(matches!(r, Resolved::Image { source: Source::Favicon, content_type: "image/png", .. }), "{r:?}");
        assert_eq!(
            net.asked(),
            vec![
                "srv _avatars-sec._tcp.example.org".to_string(),
                gravatar.clone(),
                libravatar.clone(),
                "https://example.org/apple-touch-icon.png".into(),
                "https://example.org/favicon.ico".into(),
            ]
        );
    }

    #[tokio::test]
    async fn libravatar_federation_through_srv() {
        let hash = avatar_hash("bo@example.org");
        // Asked on 443 whatever port the SRV record names (sender images are https on 443 only).
        let mut net = FakeNet::default().http(&format!("https://avatars.example.org/avatar/{hash}?s=96&d=404"), PNG, "image/png");
        net.srv.insert("_avatars-sec._tcp.example.org".into(), ("avatars.example.org".into(), 8443));
        let r = resolve(&net, "bo@example.org", Sources { gravatar: true, ..Default::default() }).await;
        assert!(matches!(r, Resolved::Image { source: Source::Gravatar, .. }));
        assert!(!net.asked().iter().any(|a| a.contains("gravatar.com")), "the domain's own server only");
    }

    #[tokio::test]
    async fn favicons_never_for_freemail_and_fall_back_to_the_registrable_domain() {
        let net = FakeNet::default().http("https://gmail.com/favicon.ico", PNG, "image/x-icon");
        assert_eq!(resolve(&net, "a@gmail.com", Sources { favicon: true, ..Default::default() }).await, Resolved::Nothing { retry_soon: false });
        assert!(net.asked().is_empty());

        let net = FakeNet::default().http("https://example.com/apple-touch-icon.png", PNG, "image/png");
        let r = resolve(&net, "a@news.example.com", Sources { favicon: true, ..Default::default() }).await;
        assert!(matches!(r, Resolved::Image { source: Source::Favicon, .. }));

        let net = FakeNet::default().http_miss("https://example.com/favicon.ico", Miss::Transient);
        assert_eq!(resolve(&net, "a@example.com", Sources { favicon: true, ..Default::default() }).await, Resolved::Nothing { retry_soon: true });
    }

    #[tokio::test]
    async fn the_icon_the_home_page_declares_when_the_usual_paths_have_none() {
        let favicon = Sources { favicon: true, ..Default::default() };
        // loopia.se-like: the home page redirects to www., which declares its icons.
        let head = r#"<html><head><link rel="icon" href="/img/fav-16.png" sizes="16x16"><link rel="icon" type="image/png" sizes="64x64" href="/img/fav-64.png"></head>"#;
        let net = FakeNet::default()
            .redirect("https://shop.example/", "https://www.shop.example/sv")
            .page("https://www.shop.example/sv", head)
            .http("https://www.shop.example/img/fav-64.png", PNG, "image/png");
        let r = resolve(&net, "info@shop.example", favicon).await;
        assert!(matches!(r, Resolved::Image { source: Source::Favicon, content_type: "image/png", .. }), "{r:?}");
        assert_eq!(
            net.asked(),
            vec![
                "https://shop.example/apple-touch-icon.png",
                "https://shop.example/favicon.ico",
                "page https://shop.example/",
                "page https://www.shop.example/sv",
                "https://www.shop.example/img/fav-64.png",
            ]
        );

        // A subdomain: its own home page, then the registrable domain's.
        let net = FakeNet::default()
            .page("https://example.com/", r#"<link rel="apple-touch-icon" href="https://cdn.example.net/touch.png">"#)
            .http("https://cdn.example.net/touch.png", PNG, "image/png");
        let r = resolve(&net, "a@news.example.com", favicon).await;
        assert!(matches!(r, Resolved::Image { source: Source::Favicon, .. }), "{r:?}");
        assert!(net.asked().contains(&"page https://news.example.com/".to_string()));

        // The declared icon must pass the raster checks; HTML is not an image.
        let net = FakeNet::default().page("https://shop.example/", head).http("https://shop.example/img/fav-64.png", b"<html>", "image/png");
        assert_eq!(resolve(&net, "info@shop.example", favicon).await, Resolved::Nothing { retry_soon: false });

        // Redirects elsewhere, over http, or too many are not followed.
        for to in ["https://evil.example/", "http://www.shop.example/", "https://www.shop.example:8443/"] {
            let net = FakeNet::default().redirect("https://shop.example/", to).page(to, head).http("https://evil.example/img/fav-64.png", PNG, "image/png");
            assert_eq!(resolve(&net, "info@shop.example", favicon).await, Resolved::Nothing { retry_soon: false }, "{to}");
            assert!(!net.asked().contains(&format!("page {to}")), "{to} not fetched");
        }
        let net = FakeNet::default()
            .redirect("https://shop.example/", "https://www.shop.example/1")
            .redirect("https://www.shop.example/1", "https://www.shop.example/2")
            .redirect("https://www.shop.example/2", "https://www.shop.example/3")
            .redirect("https://www.shop.example/3", "https://www.shop.example/4")
            .page("https://www.shop.example/4", head)
            .http("https://www.shop.example/img/fav-64.png", PNG, "image/png");
        assert_eq!(resolve(&net, "info@shop.example", favicon).await, Resolved::Nothing { retry_soon: false });
        assert!(!net.asked().contains(&"page https://www.shop.example/4".to_string()));

        // A home page that fails is retried soon.
        let mut net = FakeNet::default();
        net.pages.insert("https://shop.example/".into(), Err(Miss::Transient));
        assert_eq!(resolve(&net, "info@shop.example", favicon).await, Resolved::Nothing { retry_soon: true });
    }

    #[tokio::test]
    async fn no_sources_ask_nothing() {
        let net = bimi_net();
        assert_eq!(resolve(&net, "a@shop.example", Sources::default()).await, Resolved::Nothing { retry_soon: false });
        assert!(net.asked().is_empty());
    }

    #[test]
    fn cache_lifetimes() {
        let found = Resolved::Image { bytes: PNG.to_vec(), content_type: "image/png", source: Source::Gravatar };
        let e = entry_for(&found, 1000);
        assert_eq!((e.ttl, e.ct.as_deref(), e.src.as_deref()), (30 * 86400, Some("image/png"), Some("gravatar")));
        assert!(e.fresh(1000 + 30 * 86400 - 1) && !e.fresh(1000 + 30 * 86400));
        let none = entry_for(&Resolved::Nothing { retry_soon: false }, 1000);
        assert_eq!(none.ttl, 7 * 86400);
        assert!(none.ct.is_none());
        assert_eq!(entry_for(&Resolved::Nothing { retry_soon: true }, 1000).ttl, 3600);
        let bimi = Step::Bimi { own: Some("example.com".into()), org: None };
        assert!(is_key(&bimi.key()));
        assert_ne!(bimi.key(), Step::Favicon { host: "example.com".into() }.key());
        assert!(!is_key("../../etc/passwd") && !is_key(&"A".repeat(64)));
    }

    const BIMI_ONLY: Sources = Sources { bimi: true, gravatar: false, favicon: false };

    fn image_key(a: &Answer) -> &str {
        match a {
            Answer::Image { key, .. } => key,
            other => panic!("no image: {other:?}"),
        }
    }

    fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
        std::fs::read_dir(dir).map(|r| r.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == ext)).collect()).unwrap_or_default()
    }

    #[tokio::test]
    async fn lookups_are_cached_on_disk() {
        let dir = tempfile::TempDir::new().unwrap();
        let net = Arc::new(bimi_net());
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), Limits::default());
        let found = svc.lookup("u1", "a@shop.example", BIMI_ONLY, When::Display).await;
        let key = image_key(&found).to_string();
        let (bytes, ct) = svc.image("u1", &key).await.unwrap();
        assert_eq!(ct, "image/svg+xml");
        assert!(bytes.starts_with(b"<svg"));
        assert!(dir.path().join("u1/imgcache/avatars").join(format!("{key}.json")).exists());
        assert!(svc.image("u2", &key).await.is_none(), "per user");
        let asked = net.asked().len();
        assert_eq!(svc.lookup("u1", "a@shop.example", BIMI_ONLY, When::Display).await, found);
        assert_eq!(net.asked().len(), asked, "from the cache");

        // A miss is remembered too.
        assert_eq!(svc.lookup("u1", "nobody@other.example", BIMI_ONLY, When::Display).await, Answer::Nothing);
        let miss_key = Step::Bimi { own: Some("other.example".into()), org: None }.key();
        let entry = read_entry(&dir.path().join("u1/imgcache/avatars"), &miss_key).await.unwrap();
        assert_eq!(entry.ttl, NEGATIVE_TTL.as_secs());
        assert!(svc.image("u1", &miss_key).await.is_none());
        assert_eq!(svc.lookup("../x", "a@shop.example", BIMI_ONLY, When::Display).await, Answer::Nothing, "unsafe user");
    }

    #[tokio::test]
    async fn one_lookup_and_one_image_per_domain() {
        let dir = tempfile::TempDir::new().unwrap();
        let avatars = dir.path().join("u1/imgcache/avatars");
        let net = Arc::new(bimi_net().slow("logo.svg", Duration::from_millis(200)));
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), Limits::default());

        // 50 addresses of one domain at once (and another user's): one lookup.
        let lookups = (0..50)
            .map(|i| (if i == 49 { "u2" } else { "u1" }, format!("n{i}@shop.example")))
            .map(|(user, email)| {
                let svc = Arc::clone(&svc);
                async move { svc.lookup(user, &email, BIMI_ONLY, When::Display).await }
            });
        let answers = futures::future::join_all(lookups).await;
        let key = image_key(&answers[0]).to_string();
        assert!(answers.iter().all(|a| image_key(a) == key), "{answers:?}");
        let asked = net.asked();
        assert_eq!(asked.iter().filter(|a| a.ends_with("logo.svg")).count(), 1, "{asked:?}");
        assert_eq!(asked.iter().filter(|a| *a == "txt _dmarc.shop.example").count(), 1, "{asked:?}");

        // Stored once per domain, for each user who asked.
        assert_eq!(files(&avatars, "img").len(), 1);
        assert!(svc.image("u2", &key).await.is_some(), "the other user's cache has it too");

        // Later addresses of the domain come from the cache.
        let before = net.asked().len();
        assert_eq!(image_key(&svc.lookup("u1", "someone.else@shop.example", BIMI_ONLY, When::Display).await), key);
        assert_eq!(net.asked().len(), before);
    }

    #[tokio::test]
    async fn a_slow_domain_holds_two_slots_of_its_user_and_waits_are_short() {
        let limits = Limits { slots: 3, user_slots: 2, display_wait: Duration::from_millis(200), ..Limits::default() };
        let dir = tempfile::TempDir::new().unwrap();
        // Domains named tarpit* answer after 4 s.
        let net = Arc::new(bimi_net().slow("tarpit", Duration::from_millis(4000)));
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), limits);
        let timed = |user: &'static str, email: String| {
            let svc = Arc::clone(&svc);
            async move {
                let t = Instant::now();
                let a = svc.lookup(user, &email, BIMI_ONLY, When::Display).await;
                (a, t.elapsed())
            }
        };

        // u1 shows five senders on tarpit domains: two run, three answer
        // "later" after the short wait; u3 still gets a slot meanwhile.
        let mut round: Vec<_> = (1..=5).map(|i| timed("u1", format!("a@tarpit{i}.example"))).collect();
        round.push(timed("u3", "news@shop.example".into()));
        let out = futures::future::join_all(round).await;
        let later: Vec<_> = out[..5].iter().filter(|(a, _)| *a == Answer::Later).collect();
        assert_eq!(later.len(), 3, "{out:?}");
        assert!(later.iter().all(|(_, t)| *t < Duration::from_millis(3000)), "{out:?}");
        assert_eq!(out[..5].iter().filter(|(a, _)| *a == Answer::Nothing).count(), 2);
        assert!(matches!(out[5].0, Answer::Image { .. }), "{out:?}");
        assert!(out[5].1 < Duration::from_millis(3000), "not held up by u1: {out:?}");

        // "Later" is not remembered: the next view asks again.
        let avatars = dir.path().join("u1/imgcache/avatars");
        let remembered = files(&avatars, "json").len();
        assert_eq!(remembered, 2);

        // Every slot taken (u1 two, u2 one): u4 answers "later" quickly, then finds it.
        // u4 asks only once the three slow lookups hold every slot (which
        // future gets a slot first is not ordered on a busy test machine).
        let mut slow: Vec<_> = (6..=7).map(|i| timed("u1", format!("a@tarpit{i}.example"))).collect();
        slow.push(timed("u2", "a@tarpit8.example".into()));
        let slots = Arc::clone(&svc.slots);
        let late = async move {
            while slots.available_permits() > 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            timed("u4", "news@shop.example".into()).await
        };
        let (_, (answer, took)) = tokio::join!(futures::future::join_all(slow), late);
        assert_eq!(answer, Answer::Later, "{answer:?} after {took:?}");
        assert!(took < Duration::from_millis(3000), "{took:?}");
        assert!(matches!(svc.lookup("u4", "news@shop.example", BIMI_ONLY, When::Display).await, Answer::Image { .. }));
    }

    #[tokio::test]
    async fn new_lookups_are_limited_per_user_and_hour() {
        let limits = Limits { per_hour: 3, ..Limits::default() };
        let dir = tempfile::TempDir::new().unwrap();
        let net = Arc::new(FakeNet::default());
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), limits);
        for i in 0..3 {
            assert_eq!(svc.lookup("u1", &format!("a@d{i}.example"), BIMI_ONLY, When::Display).await, Answer::Nothing);
        }
        assert_eq!(svc.lookup("u1", "a@d3.example", BIMI_ONLY, When::Display).await, Answer::Later);
        let key = Step::Bimi { own: Some("d3.example".into()), org: None }.key();
        assert!(read_entry(&dir.path().join("u1/imgcache/avatars"), &key).await.is_none(), "not remembered");

        // What is cached is still answered, other users have their own
        // budget, and new mail has its own.
        let before = net.asked().len();
        assert_eq!(svc.lookup("u1", "b@d0.example", BIMI_ONLY, When::Display).await, Answer::Nothing);
        assert_eq!(net.asked().len(), before);
        assert_eq!(svc.lookup("u2", "a@d3.example", BIMI_ONLY, When::Display).await, Answer::Nothing);
        assert_eq!(svc.lookup("u1", "a@d4.example", BIMI_ONLY, When::Delivery).await, Answer::Nothing);
    }

    #[tokio::test]
    async fn the_cache_of_a_user_is_kept_under_its_size() {
        let limits = Limits { cache_bytes: 3000, prune_every: 1, ..Limits::default() };
        let dir = tempfile::TempDir::new().unwrap();
        let mut icon = PNG.to_vec();
        icon.resize(1000, 0);
        let mut net = FakeNet::default();
        for i in 0..4 {
            net = net.http(&format!("https://h{i}.example/apple-touch-icon.png"), &icon, "image/png");
        }
        let svc = service_with(dir.path().to_str().unwrap(), Arc::new(net), limits);
        let favicon = Sources { favicon: true, ..Default::default() };
        let mut keys = Vec::new();
        for i in 0..4 {
            keys.push(image_key(&svc.lookup("u1", &format!("a@h{i}.example"), favicon, When::Display).await).to_string());
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let avatars = dir.path().join("u1/imgcache/avatars");
        let total: u64 = std::fs::read_dir(&avatars).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
        assert!(total <= 3000, "{total}");
        assert!(svc.image("u1", &keys[3]).await.is_some(), "the newest is kept");
        assert!(svc.image("u1", &keys[0]).await.is_none(), "the oldest went");
    }

    #[tokio::test]
    async fn display_lookups_ask_only_the_registrable_domain() {
        let mut net = FakeNet::default()
            .txt("_dmarc.u8f3a.tracker.com", &["v=DMARC1; p=reject"])
            .txt("default._bimi.u8f3a.tracker.com", &["v=BIMI1; l=https://u8f3a.tracker.com/logo.svg"])
            .txt("_dmarc.tracker.com", &["v=DMARC1; p=reject"])
            .txt("default._bimi.tracker.com", &["v=BIMI1; l=https://cdn.tracker.com/logo.svg"])
            .http("https://cdn.tracker.com/logo.svg", LOGO.as_bytes(), "image/svg+xml");
        net.srv.insert("_avatars-sec._tcp.u8f3a.tracker.com".into(), ("avatars.u8f3a.tracker.com".into(), 443));
        let net = Arc::new(net);
        let dir = tempfile::TempDir::new().unwrap();
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), Limits::default());
        let found = svc.lookup("u1", "news@u8f3a.tracker.com", ALL, When::Display).await;
        assert_eq!(image_key(&found), Step::Bimi { own: None, org: Some("tracker.com".into()) }.key());
        assert_eq!(net.asked(), vec!["txt _dmarc.tracker.com", "txt default._bimi.tracker.com", "https://cdn.tracker.com/logo.svg"]);

        // Gravatar and site icons: still nothing about the subdomain, no SRV
        // (the domain's own avatar server would get the address's hash).
        let net = Arc::new(FakeNet::default());
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), Limits::default());
        assert_eq!(svc.lookup("u2", "news@u8f3a.tracker.com", ALL, When::Display).await, Answer::Nothing);
        let asked = net.asked();
        assert!(!asked.iter().any(|a| a.contains("u8f3a") || a.starts_with("srv ")), "{asked:?}");
        assert!(asked.iter().any(|a| a.starts_with("https://gravatar.com/avatar/")), "{asked:?}");
        assert!(asked.contains(&"https://tracker.com/favicon.ico".to_string()), "{asked:?}");
    }

    #[tokio::test]
    async fn new_mail_is_looked_up_at_delivery_and_shown_from_the_cache() {
        let net = Arc::new(
            FakeNet::default()
                .txt("_dmarc.news.example.com", &["v=DMARC1; p=reject"])
                .txt("default._bimi.news.example.com", &["v=BIMI1; l=https://news.example.com/n.svg"])
                .http("https://news.example.com/n.svg", LOGO.as_bytes(), "image/svg+xml")
                .txt("_dmarc.example.com", &["v=DMARC1; p=reject"])
                .txt("default._bimi.example.com", &["v=BIMI1; l=https://example.com/b.svg"])
                .http("https://example.com/b.svg", LOGO.as_bytes(), "image/svg+xml"),
        );
        let dir = tempfile::TempDir::new().unwrap();
        let svc = service_with(dir.path().to_str().unwrap(), net.clone(), Limits::default());
        svc.prefetch("u1", vec!["Info@News.Example.com".into(), "info@news.example.com".into(), "not an address".into()], BIMI_ONLY).await.unwrap();
        let asked = net.asked();
        assert_eq!(asked.iter().filter(|a| *a == "https://news.example.com/n.svg").count(), 1, "{asked:?}");

        // Shown later: from the cache, the subdomain's own logo, for every address there.
        let sub = Step::Bimi { own: Some("news.example.com".into()), org: Some("example.com".into()) }.key();
        for email in ["info@news.example.com", "other@news.example.com"] {
            assert_eq!(image_key(&svc.lookup("u1", email, BIMI_ONLY, When::Display).await), sub);
        }
        assert_eq!(net.asked().len(), asked.len(), "nothing asked when shown");

        // A subdomain no mail arrived from: through example.com only.
        let found = svc.lookup("u1", "x@promo.example.com", BIMI_ONLY, When::Display).await;
        assert_eq!(image_key(&found), Step::Bimi { own: None, org: Some("example.com".into()) }.key());
        assert!(!net.asked().iter().any(|a| a.contains("promo")));
    }
}

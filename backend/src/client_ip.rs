//! Who a request comes from: the client's address behind the proxies in
//! `TRUSTED_PROXIES` (and `CLIENT_IP_HEADER`), the rate-limit key made of it,
//! and whether the answer's cookies are Secure (`COOKIE_SECURE`). Extractors
//! and helpers for the routes, MCP and its OAuth endpoints, WebDAV and the
//! demo.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Request, header};
use ipnet::IpNet;
use tower_governor::GovernorError;
use tower_governor::key_extractor::KeyExtractor;

use crate::config::AppConfig;

/// Parse a comma-separated list of CIDR strings into IpNet values.
///
/// Bare addresses without a prefix length (e.g. "127.0.0.1") are accepted and
/// normalized to host networks (/32 for IPv4, /128 for IPv6). Entries that are
/// neither valid CIDRs nor valid IP addresses are logged and skipped so a typo
/// degrades gracefully (falls back to socket IP) rather than crashing startup.
fn parse_trusted_proxies(raw: &str) -> Vec<IpNet> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|s| {
            if let Ok(net) = s.parse::<IpNet>() {
                return Some(net);
            }
            if let Ok(addr) = s.parse::<IpAddr>() {
                return Some(IpNet::from(addr));
            }
            tracing::warn!(entry = s, "TRUSTED_PROXIES: unrecognised entry, skipping");
            None
        })
        .collect()
}

/// How the client's address is found behind a proxy: the proxies in
/// `TRUSTED_PROXIES`, and the header named by `CLIENT_IP_HEADER` (lower
/// case), if any.
#[derive(Debug, Clone, Default)]
pub(crate) struct ClientIpRule {
    trusted: Vec<IpNet>,
    header: Option<String>,
}

impl ClientIpRule {
    pub(crate) fn from_config(config: &AppConfig) -> Self {
        Self::new(&config.trusted_proxies, &config.client_ip_header)
    }

    fn new(trusted: &str, header: &str) -> Self {
        let header = header.trim().to_ascii_lowercase();
        let header = (!header.is_empty() && header != "x-forwarded-for").then_some(header);
        ClientIpRule { trusted: parse_trusted_proxies(trusted), header }
    }

    fn is_trusted(&self, ip: &IpAddr) -> bool {
        let ip = canonical(*ip);
        self.trusted.iter().any(|net| net.contains(&ip))
    }
}

/// An IPv4-mapped IPv6 address as the IPv4 address it is.
fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        v4 => v4,
    }
}

/// The client's IP address for a request.
///
/// Forwarded headers are only read when the TCP connection came from a
/// proxy in `TRUSTED_PROXIES`; otherwise (or with none configured) the
/// socket peer address is used.
///
/// `X-Forwarded-For` is read from the right: each proxy appends the address
/// it saw, so the entries left of the last trusted proxy's are whatever the
/// client sent. The first address from the right that is not a trusted proxy
/// is the client. A header named by `CLIENT_IP_HEADER` (for example
/// `X-Real-IP`, set by the proxy) is read instead when configured: the proxy
/// must set it, replacing any the client sent. Without that setting
/// `X-Real-IP` is ignored (a proxy that passes it on unchanged would let the
/// client choose its address).
fn client_ip(rule: &ClientIpRule, socket_ip: Option<IpAddr>, headers: &HeaderMap) -> IpAddr {
    let Some(socket) = socket_ip else { return IpAddr::V4(Ipv4Addr::LOCALHOST) };
    if !rule.is_trusted(&socket) {
        return socket;
    }
    if let Some(name) = &rule.header {
        // One value, set by the proxy (several would be the client's too).
        let mut values = headers.get_all(name.as_str()).iter();
        if let (Some(v), None) = (values.next(), values.next())
            && let Some(ip) = v.to_str().ok().and_then(parse_forwarded_ip)
        {
            return ip;
        }
    }
    // Every X-Forwarded-For line, in order, read from the right.
    let hops: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .collect();
    let mut client = socket;
    let mut used = false;
    for hop in hops.iter().rev() {
        let Some(ip) = parse_forwarded_ip(hop) else {
            // Not an address (garbage, or `unknown`): nothing left of it can be believed.
            break;
        };
        used = true;
        if !rule.is_trusted(&ip) {
            return ip;
        }
        client = ip;
    }
    if real_ip_hint_due(rule, used, headers) {
        warn_real_ip_once();
    }
    client
}

/// One address of a forwarded header: a bare IPv4 or IPv6 address, or one
/// with a port (`192.0.2.1:5678`, `[2001:db8::1]:443`) or in brackets
/// (`[2001:db8::1]`), as some proxies write them. An IPv4-mapped IPv6
/// address is its IPv4 address.
fn parse_forwarded_ip(s: &str) -> Option<IpAddr> {
    let s = s.trim();
    let ip = s
        .parse::<IpAddr>()
        .ok()
        .or_else(|| s.parse::<SocketAddr>().ok().map(|a| a.ip()))
        .or_else(|| s.strip_prefix('[')?.strip_suffix(']')?.parse::<IpAddr>().ok())?;
    Some(canonical(ip))
}

/// Whether a request from a trusted proxy suggests `CLIENT_IP_HEADER` is
/// missing: no usable `X-Forwarded-For`, but an `X-Real-IP`, and no header
/// configured (so every client would look like the proxy).
fn real_ip_hint_due(rule: &ClientIpRule, used_forwarded_for: bool, headers: &HeaderMap) -> bool {
    rule.header.is_none() && !used_forwarded_for && headers.contains_key("x-real-ip")
}

/// Logged once per process: see [`real_ip_hint_due`].
fn warn_real_ip_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "a request from a trusted proxy has X-Real-IP but no usable X-Forwarded-For: every client \
             counts as the proxy's address. Have the proxy set X-Forwarded-For, or set \
             CLIENT_IP_HEADER=X-Real-IP (the proxy must then overwrite any X-Real-IP the client sent)"
        );
    });
}

/// Extractor for the client's IP address (see `client_ip`), trusting
/// forwarded headers per the configured `TRUSTED_PROXIES`.
pub(crate) struct ClientIp(pub IpAddr);

impl<S> axum::extract::FromRequestParts<S> for ClientIp
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let socket_ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip());
        let rule = parts.extensions.get::<Arc<AppConfig>>().map(|c| ClientIpRule::from_config(c)).unwrap_or_default();
        Ok(ClientIp(client_ip(&rule, socket_ip, &parts.headers)))
    }
}

/// Whether the connection came from a proxy in `TRUSTED_PROXIES`, so that
/// its forwarded headers (`X-Forwarded-Host`, ...) may be believed; the
/// same rule as `client_ip`.
pub(crate) struct FromTrustedProxy(pub bool);

impl<S> axum::extract::FromRequestParts<S> for FromTrustedProxy
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        let socket_ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip());
        let rule = parts.extensions.get::<Arc<AppConfig>>().map(|c| ClientIpRule::from_config(c)).unwrap_or_default();
        Ok(FromTrustedProxy(socket_ip.is_some_and(|ip| rule.is_trusted(&ip))))
    }
}

/// Whether the cookies set in answer to this request get `Secure`
/// (COOKIE_SECURE, see [`secure_cookies`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SecureCookies(pub bool);

impl<S> axum::extract::FromRequestParts<S> for SecureCookies
where
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        _state: &S,
    ) -> Result<Self, Self::Rejection> {
        Ok(SecureCookies(secure_cookies_of(parts)))
    }
}

/// [`SecureCookies`] of a request (also for the chat routes, rave-chat's).
pub(crate) fn secure_cookies_of(parts: &axum::http::request::Parts) -> bool {
    // No config: the safe answer.
    let Some(config) = parts.extensions.get::<Arc<AppConfig>>() else { return true };
    let socket_ip = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|ci| ci.0.ip());
    let trusted = socket_ip.is_some_and(|ip| ClientIpRule::from_config(config).is_trusted(&ip));
    secure_cookies(config, trusted, &parts.headers)
}

/// Whether cookies set in answer to a request get `Secure`.
///
/// COOKIE_SECURE=true / false decide alone. With `auto` (the default) the
/// question is whether the browser reached Rave over https, and any sign of
/// that is enough: WEBAUTHN_RP_ORIGIN is https (the address people open Rave
/// on), the proxy says so in `X-Forwarded-Proto` or `Forwarded: proto=`, or
/// the page that sent the request is https (`Origin`, `Referer`). Only a
/// request with none of them (plain http straight to Rave, or through a
/// proxy that says http) gets cookies without `Secure`.
///
/// Headers only ever add `Secure`, never take it away, so a forged one
/// cannot weaken anyone's cookies: it changes only the answer to the
/// request that carries it (whose sender could read that answer anyway),
/// and a cookie wrongly marked `Secure` over http is merely not kept. That
/// is also why a forwarded https from a peer outside TRUSTED_PROXIES still
/// counts (a proxy missing from TRUSTED_PROXIES must not cost its users the
/// flag); it is logged once, as the proxy should be listed.
pub(crate) fn secure_cookies(config: &AppConfig, from_trusted_proxy: bool, headers: &HeaderMap) -> bool {
    match config.cookie_secure_mode() {
        crate::config::CookieSecure::Always => true,
        crate::config::CookieSecure::Never => false,
        crate::config::CookieSecure::Auto => {
            if config.public_origin_is_https() || page_is_https(headers) {
                return true;
            }
            if forwarded_https(headers) {
                if !from_trusted_proxy {
                    warn_untrusted_https_once();
                }
                return true;
            }
            false
        }
    }
}

/// A proxy's word that the browser's connection was https:
/// `X-Forwarded-Proto` (any entry, as a chain of proxies lists one each) or
/// `Forwarded: proto=https` (RFC 7239).
pub(crate) fn forwarded_https(headers: &HeaderMap) -> bool {
    let values = |name: &str| headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).map(str::to_string).collect::<Vec<_>>();
    let xfp = values("x-forwarded-proto")
        .into_iter()
        .any(|v| v.split(',').any(|p| p.trim().eq_ignore_ascii_case("https")));
    let forwarded = values("forwarded").into_iter().any(|v| {
        v.split([',', ';']).any(|pair| {
            let mut kv = pair.splitn(2, '=');
            let (k, val) = (kv.next().unwrap_or("").trim(), kv.next().unwrap_or("").trim().trim_matches('"'));
            k.eq_ignore_ascii_case("proto") && val.eq_ignore_ascii_case("https")
        })
    });
    xfp || forwarded
}

/// The page that sent the request is https: its `Origin` (sent by browsers
/// on every POST, PUT, DELETE and cross-origin fetch) or `Referer`.
fn page_is_https(headers: &HeaderMap) -> bool {
    let https = |name: header::HeaderName| {
        headers.get(name).and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim().get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")))
    };
    https(header::ORIGIN) || https(header::REFERER)
}

/// Logged once per process: see [`secure_cookies`].
fn warn_untrusted_https_once() {
    static WARNED: std::sync::Once = std::sync::Once::new();
    WARNED.call_once(|| {
        tracing::warn!(
            "a request with X-Forwarded-Proto/Forwarded https came from an address outside TRUSTED_PROXIES: \
             its cookies are Secure all the same, but list the proxy in TRUSTED_PROXIES so Rave sees the \
             clients' addresses"
        );
    });
}

/// The cookie mode in effect, for the log at start.
pub fn log_cookie_mode(config: &AppConfig) {
    match config.cookie_secure_mode() {
        crate::config::CookieSecure::Always => tracing::info!("Cookies: always Secure (COOKIE_SECURE=true)"),
        crate::config::CookieSecure::Never => tracing::warn!(
            "Cookies: never Secure (COOKIE_SECURE=false); sessions can leak over plain http. \
             Use COOKIE_SECURE=auto unless something in front of Rave needs this"
        ),
        crate::config::CookieSecure::Auto if config.public_origin_is_https() => {
            tracing::info!("Cookies: Secure (COOKIE_SECURE=auto, WEBAUTHN_RP_ORIGIN is https)")
        }
        crate::config::CookieSecure::Auto => tracing::info!(
            "Cookies: COOKIE_SECURE=auto, Secure on requests that came over https (X-Forwarded-Proto, \
             Forwarded, or an https Origin/Referer), without Secure on plain http"
        ),
    }
}

/// Per-IP key extractor for rate limiting, keyed by `client_ip`; an IPv6
/// address by its /64 (one host usually has the whole prefix to pick from).
#[derive(Debug, Clone)]
pub(crate) struct RealIpKeyExtractor {
    pub(crate) rule: ClientIpRule,
}

/// The rate-limit key of `ip`: itself for IPv4, its /64 for IPv6.
pub(crate) fn rate_limit_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => IpAddr::V6(std::net::Ipv6Addr::from(u128::from(v6) & !((1u128 << 64) - 1))),
        },
        v4 => v4,
    }
}

impl KeyExtractor for RealIpKeyExtractor {
    type Key = IpAddr;

    fn extract<T>(&self, req: &Request<T>) -> Result<Self::Key, GovernorError> {
        let socket_ip = req
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci: &ConnectInfo<SocketAddr>| ci.0.ip());

        Ok(rate_limit_key(client_ip(&self.rule, socket_ip, req.headers())))
    }
}

#[cfg(test)]
mod extractor_tests {
    use super::*;
    use std::net::SocketAddr;

    fn make_req(socket: Option<&str>, headers: &[(&str, &str)]) -> axum::http::Request<()> {
        let mut builder = axum::http::Request::builder();
        for (name, val) in headers {
            builder = builder.header(*name, *val);
        }
        let mut req = builder.body(()).unwrap();
        if let Some(s) = socket {
            let addr: SocketAddr = s.parse().unwrap();
            req.extensions_mut().insert(ConnectInfo(addr));
        }
        req
    }

    fn trusted() -> RealIpKeyExtractor {
        RealIpKeyExtractor { rule: ClientIpRule::new("10.0.0.1/32,172.28.0.0/24", "") }
    }

    fn with_header(header: &str) -> RealIpKeyExtractor {
        RealIpKeyExtractor { rule: ClientIpRule::new("10.0.0.1/32,172.28.0.0/24", header) }
    }

    fn untrusted() -> RealIpKeyExtractor {
        RealIpKeyExtractor { rule: ClientIpRule::default() }
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    // --- extractor behaviour ---

    #[test]
    fn untrusted_socket_ignores_x_real_ip() {
        let ip = trusted().extract(&make_req(Some("1.2.3.4:1234"), &[("x-real-ip", "9.9.9.9")])).unwrap();
        assert_eq!(ip, "1.2.3.4".parse::<IpAddr>().unwrap());
    }

    /// The client sends X-Real-IP itself and a proxy that neither sets nor
    /// strips it (Caddy's default) passes it on. Before: believed, so each
    /// request chose its own address (rate limits, lockouts per source).
    #[test]
    fn x_real_ip_is_ignored_unless_configured() {
        let req = make_req(Some("10.0.0.1:1234"), &[("x-real-ip", "203.0.113.5"), ("x-forwarded-for", "198.51.100.9")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("198.51.100.9"));
        assert_eq!(with_header("X-Real-IP").extract(&req).unwrap(), ip("203.0.113.5"), "CLIENT_IP_HEADER=X-Real-IP");
        // Configured but missing (or sent twice): X-Forwarded-For as usual.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "198.51.100.9")]);
        assert_eq!(with_header("X-Real-IP").extract(&req).unwrap(), ip("198.51.100.9"));
        let req = make_req(Some("10.0.0.1:1234"), &[("x-real-ip", "1.1.1.1"), ("x-real-ip", "2.2.2.2")]);
        assert_eq!(with_header("x-real-ip").extract(&req).unwrap(), ip("10.0.0.1"));
    }

    /// The client sends `X-Forwarded-For: <anything>` and the proxy appends
    /// the address it saw. Before: the leftmost entry, chosen by the client.
    #[test]
    fn x_forwarded_for_is_read_from_the_right() {
        let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "1.2.3.4, 203.0.113.5")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("203.0.113.5"));
        // Two trusted proxies in a row are skipped.
        let req = make_req(Some("172.28.0.3:1234"), &[("x-forwarded-for", "9.9.9.9, 203.0.113.5, 10.0.0.1")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("203.0.113.5"));
        // Several header lines count as one list, in order.
        let mut req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "9.9.9.9")]);
        req.headers_mut().append("x-forwarded-for", "203.0.113.6".parse().unwrap());
        assert_eq!(trusted().extract(&req).unwrap(), ip("203.0.113.6"));
        // Only trusted proxies: the leftmost of them.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "172.28.0.9")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("172.28.0.9"));
        // Garbage stops the walk at the last address believed.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "203.0.113.5, unknown, 172.28.0.9")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("172.28.0.9"));
        // An IPv4-mapped proxy address is the IPv4 one.
        let req = make_req(Some("[::ffff:10.0.0.1]:1234"), &[("x-forwarded-for", "203.0.113.5")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("203.0.113.5"));
    }

    /// Some proxies write the address they saw with its port, or an IPv6
    /// one in brackets. Before: not an address, so the walk stopped and every
    /// client counted as the proxy.
    #[test]
    fn forwarded_addresses_with_ports_or_brackets_are_read() {
        for (entry, want) in [
            ("203.0.113.5:5678", "203.0.113.5"),
            ("[2001:db8::1]:443", "2001:db8::1"),
            ("[2001:db8::1]", "2001:db8::1"),
            ("[::ffff:203.0.113.5]:80", "203.0.113.5"),
        ] {
            let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", entry)]);
            assert_eq!(client_ip(&trusted().rule, Some(ip("10.0.0.1")), req.headers()), ip(want), "{entry}");
        }
        // A trusted proxy's own entry with a port is skipped like a bare one.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-forwarded-for", "203.0.113.5, 172.28.0.9:4433")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("203.0.113.5"));
        // CLIENT_IP_HEADER values too.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-real-ip", "[2001:db8::7]:443")]);
        assert_eq!(client_ip(&with_header("X-Real-IP").rule, Some(ip("10.0.0.1")), req.headers()), ip("2001:db8::7"));
        // Still not addresses.
        for bad in ["unknown", "[2001:db8::1", "203.0.113.5:", "_hidden"] {
            assert_eq!(parse_forwarded_ip(bad), None, "{bad}");
        }
    }

    /// A trusted proxy that sends only X-Real-IP (without CLIENT_IP_HEADER)
    /// makes every client the proxy: that is worth a warning (logged once).
    #[test]
    fn x_real_ip_without_forwarded_for_is_pointed_out() {
        let headers = |h: &[(&str, &str)]| make_req(None, h).headers().clone();
        let rule = ClientIpRule::new("10.0.0.1/32", "");
        assert!(real_ip_hint_due(&rule, false, &headers(&[("x-real-ip", "203.0.113.5")])));
        assert!(!real_ip_hint_due(&rule, true, &headers(&[("x-real-ip", "203.0.113.5")])), "X-Forwarded-For was used");
        assert!(!real_ip_hint_due(&rule, false, &headers(&[])), "no X-Real-IP");
        let configured = ClientIpRule::new("10.0.0.1/32", "X-Real-IP");
        assert!(!real_ip_hint_due(&configured, false, &headers(&[("x-real-ip", "203.0.113.5")])), "configured");
        // The request itself is answered as before: the proxy's address.
        let req = make_req(Some("10.0.0.1:1234"), &[("x-real-ip", "203.0.113.5")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("10.0.0.1"));
        let req = make_req(Some("10.0.0.1:1234"), &[("x-real-ip", "203.0.113.5"), ("x-forwarded-for", "unknown")]);
        assert_eq!(trusted().extract(&req).unwrap(), ip("10.0.0.1"));
    }

    #[test]
    fn trusted_socket_no_headers_uses_socket_ip() {
        let ip = trusted().extract(&make_req(Some("10.0.0.1:1234"), &[])).unwrap();
        assert_eq!(ip, "10.0.0.1".parse::<IpAddr>().unwrap());
    }

    #[test]
    fn no_connect_info_falls_back_to_loopback() {
        let ip = untrusted().extract(&make_req(None, &[("x-real-ip", "9.9.9.9")])).unwrap();
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::LOCALHOST));
    }

    #[test]
    fn empty_trusted_list_always_uses_socket_ip() {
        let ip = untrusted().extract(&make_req(Some("5.6.7.8:1234"), &[("x-real-ip", "9.9.9.9")])).unwrap();
        assert_eq!(ip, "5.6.7.8".parse::<IpAddr>().unwrap());
    }

    // --- parse_trusted_proxies ---

    #[test]
    fn parse_valid_cidrs() {
        let nets = parse_trusted_proxies("127.0.0.1/32,172.28.0.0/24");
        assert_eq!(nets.len(), 2);
    }

    #[test]
    fn parse_bare_ipv4_normalises_to_host() {
        let nets = parse_trusted_proxies("127.0.0.1");
        assert_eq!(nets.len(), 1);
        assert!(nets[0].contains(&"127.0.0.1".parse::<IpAddr>().unwrap()));
        assert!(!nets[0].contains(&"127.0.0.2".parse::<IpAddr>().unwrap()));
    }

    #[test]
    fn parse_bare_ipv6_normalises_to_host() {
        let nets = parse_trusted_proxies("::1");
        assert_eq!(nets.len(), 1);
        assert!(nets[0].contains(&"::1".parse::<IpAddr>().unwrap()));
    }

    #[test]
    fn parse_invalid_entry_skipped_valid_kept() {
        let nets = parse_trusted_proxies("not-an-ip,127.0.0.1/32");
        assert_eq!(nets.len(), 1);
    }

    #[test]
    fn parse_empty_string_returns_empty() {
        assert!(parse_trusted_proxies("").is_empty());
    }

    #[test]
    fn parse_whitespace_entries_ignored() {
        assert!(parse_trusted_proxies("  ,  ,  ").is_empty());
    }
}

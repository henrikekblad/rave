//! Which provider a host belongs to: its registrable domain.

/// The registrable domain (eTLD+1) of a host by the Public Suffix List
/// (the `psl` crate, ICANN and private suffixes such as duckdns.org or
/// herokuapp.com): `smtp.example.co.uk` → `example.co.uk`. `None` for an IP
/// address or a host under a suffix the list does not know: then only the
/// very same host counts. Used only to keep a login within its provider.
pub fn registrable_domain(host: &str) -> Option<String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return None;
    }
    let domain = psl::domain(host.as_bytes())?;
    if !domain.suffix().is_known() {
        return None;
    }
    String::from_utf8(domain.as_bytes().to_vec()).ok()
}

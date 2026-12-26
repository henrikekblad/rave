//! Pre-built transport configuration for IMAP and SMTP connections.
//!
//! Built once at startup from the server's configuration (the server's
//! `mail_transport::MailTransportExt::from_config`, through
//! [`TransportSettings`]). Routes and clients extract this from axum
//! extensions instead of handling certs or connection addresses themselves.
//! All TLS cert loading, trust store setup, and connect-address resolution
//! happens here so nothing leaks into HTTP or business logic layers.
use lettre::transport::smtp::client::TlsParameters;

pub struct MailTransport {
    /// Pre-built TLS connector for IMAP. Includes any custom CA cert.
    /// Used by RealImapClient for all server connections.
    pub imap_connector: async_native_tls::TlsConnector,

    /// TCP address for IMAP connections. May differ from the IMAP hostname
    /// when the server cannot reach its own public IP (hairpin NAT).
    /// The IMAP hostname is still used for TLS SNI.
    pub imap_connect_host: String,

    /// TCP address for SMTP connections. Same hairpin NAT rationale.
    /// The SMTP hostname is still used for TLS SNI and Message-ID.
    pub smtp_connect_host: String,

    /// Pre-built TLS parameters for SMTP. Includes any custom CA cert.
    /// None when SMTP host is not configured or TLS params fail to build.
    pub smtp_tls_params: Option<TlsParameters>,

    /// The configured IMAP server (host, port, TLS): the only one
    /// `imap_connect_host` stands in for. A login for any other server
    /// (ALLOW_CUSTOM_MAIL_SERVERS), even with the same hostname on another
    /// port or TLS setting, connects to its own host, never to the
    /// configured server's address.
    pub imap_host: Option<String>,
    pub imap_port: u16,
    pub imap_tls: bool,

    /// The configured SMTP host (SMTP_HOST, else IMAP_HOST), port and TLS:
    /// the only one `smtp_connect_host` and `smtp_tls_params` are for.
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_tls: bool,

    /// Policy for custom (not configured) servers, checked at every connect.
    pub allow_private_hosts: bool,
    pub imap_allowed_ports: Vec<u16>,
}

/// What [`MailTransport::new`] is built from: the server's IMAP, SMTP and
/// custom-server settings (`IMAP_HOST`, `SMTP_HOST`, their ports and connect
/// addresses, `TLS_ENABLED`, `TLS_CA_CERT_PATH`, `FETCH_ALLOW_PRIVATE_HOSTS`,
/// `FETCH_ALLOWED_PORTS`).
#[derive(Debug, Clone, Default)]
pub struct TransportSettings {
    pub tls_ca_cert_path: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: u16,
    pub imap_connect_host: Option<String>,
    pub smtp_host: Option<String>,
    pub smtp_port: u16,
    pub smtp_connect_host: Option<String>,
    pub tls_enabled: bool,
    pub allow_private_hosts: bool,
    pub imap_allowed_ports: Vec<u16>,
}

/// Whether two hostnames name the same server (case and a trailing dot aside).
pub fn same_host(a: &str, b: &str) -> bool {
    a.trim_end_matches('.').eq_ignore_ascii_case(b.trim_end_matches('.'))
}

impl MailTransport {
    pub fn new(config: &TransportSettings) -> Self {
        // Load extra CA cert from disk once. Warn and continue with system
        // roots if the path is missing or the cert is malformed.
        let extra_ca = crate::extra_ca::ExtraCa::load(config.tls_ca_cert_path.as_deref());

        // Build the IMAP TLS connector.
        let imap_connector = crate::extra_ca::imap_connector(extra_ca.as_ref());

        let imap_host = config.imap_host.as_deref().unwrap_or("localhost");
        let smtp_host_ref = config.smtp_host.as_deref().unwrap_or(imap_host);

        let imap_connect_host = config
            .imap_connect_host
            .clone()
            .unwrap_or_else(|| imap_host.to_string());

        let smtp_connect_host = config
            .smtp_connect_host
            .clone()
            .unwrap_or_else(|| smtp_host_ref.to_string());

        // Build SMTP TLS params, adding the same CA cert if provided.
        let smtp_tls_params = config.smtp_host.as_deref().and_then(|smtp_host| {
            match crate::extra_ca::smtp_params(extra_ca.as_ref(), smtp_host) {
                Ok(params) => Some(params),
                Err(e) => {
                    tracing::warn!(error = %e, "Failed to build SMTP TLS params, falling back to lettre defaults");
                    None
                }
            }
        });

        Self {
            imap_connector,
            imap_connect_host,
            smtp_connect_host,
            smtp_tls_params,
            imap_host: config.imap_host.clone(),
            imap_port: config.imap_port,
            imap_tls: config.tls_enabled,
            smtp_host: config.smtp_host.clone().or_else(|| config.imap_host.clone()),
            smtp_port: config.smtp_port,
            smtp_tls: config.tls_enabled,
            allow_private_hosts: config.allow_private_hosts,
            imap_allowed_ports: config.imap_allowed_ports.clone(),
        }
    }

    /// Where an IMAP login connects: the configured connect address for the
    /// configured server, else the custom server resolved and checked once
    /// (all addresses, private refused unless allowed).
    pub async fn imap_connect_target(
        &self,
        host: &str,
        port: u16,
        tls: bool,
    ) -> Result<crate::imap::connection::ConnectTarget, crate::net_guard::ServerCheckError> {
        if matches!(&self.imap_host, Some(configured) if same_host(configured, host) && port == self.imap_port && tls == self.imap_tls) {
            return Ok(crate::imap::connection::ConnectTarget::Host(self.imap_connect_host.clone()));
        }
        match crate::net_guard::check_server_addresses(host, port, self.allow_private_hosts, &self.imap_allowed_ports).await? {
            Some(addrs) => Ok(crate::imap::connection::ConnectTarget::Addrs(addrs)),
            None => Ok(crate::imap::connection::ConnectTarget::Host(host.trim().to_string())),
        }
    }

    /// TCP address for an SMTP login to `host`:`port` (see [`Self::imap_connect_host_for`]).
    pub fn smtp_connect_host_for<'a>(&'a self, host: &'a str, port: u16, tls: bool) -> &'a str {
        match &self.smtp_host {
            Some(configured) if same_host(configured, host) && port == self.smtp_port && tls == self.smtp_tls => &self.smtp_connect_host,
            _ => host,
        }
    }

    /// Pre-built SMTP TLS parameters, which name the configured SMTP host:
    /// only for that host, port and TLS setting (others get the defaults
    /// for their own name).
    pub fn smtp_tls_params_for(&self, host: &str, port: u16, tls: bool) -> Option<TlsParameters> {
        match &self.smtp_host {
            Some(configured) if same_host(configured, host) && port == self.smtp_port && tls == self.smtp_tls => self.smtp_tls_params.clone(),
            _ => None,
        }
    }
}

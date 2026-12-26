//! The server's side of rave-mail's `MailTransport`: built from
//! `AppConfig`, and the SMTP login for a mailbox login, which checks custom
//! servers with `smtp::identity`.
use crate::auth::session::ServerEndpoint;
use crate::config::AppConfig;
use crate::imap::client::ImapCredentials;
use crate::smtp::client::SmtpCredentials;

pub use rave_mail::mail_transport::{MailTransport, TransportSettings};
use rave_mail::mail_transport::same_host;

/// Whether `imap` is the configured IMAP server (IMAP_HOST, IMAP_PORT, TLS).
pub fn is_configured_imap(config: &AppConfig, imap: &ServerEndpoint) -> bool {
    config.imap_host.as_deref().is_some_and(|h| same_host(h.trim(), imap.host.trim()))
        && imap.port == config.imap_port
        && imap.tls == config.tls_enabled
}

impl ServerEndpoint {
    /// An IMAP login to this server.
    pub fn imap_login(&self, email: &str, password: &str) -> ImapCredentials {
        ImapCredentials { host: self.host.clone(), port: self.port, tls: self.tls, email: email.to_string(), password: password.to_string() }
    }

    /// The server of an IMAP login.
    pub fn of_imap(creds: &ImapCredentials) -> Self {
        ServerEndpoint { host: creds.host.clone(), port: creds.port, tls: creds.tls }
    }
}

/// What the server adds to [`MailTransport`].
#[allow(async_fn_in_trait)]
pub trait MailTransportExt {
    fn from_config(config: &AppConfig) -> Self;
    async fn smtp_login(
        &self,
        config: &AppConfig,
        imap: &ServerEndpoint,
        own_smtp: Option<&ServerEndpoint>,
        email: &str,
        password: &str,
    ) -> Result<Option<SmtpCredentials>, crate::error::AppError>;
}

impl MailTransportExt for MailTransport {
    fn from_config(config: &AppConfig) -> Self {
        MailTransport::new(&TransportSettings {
            tls_ca_cert_path: config.tls_ca_cert_path.clone(),
            imap_host: config.imap_host.clone(),
            imap_port: config.imap_port,
            imap_connect_host: config.imap_connect_host.clone(),
            smtp_host: config.smtp_host.clone(),
            smtp_port: config.smtp_port,
            smtp_connect_host: config.smtp_connect_host.clone(),
            tls_enabled: config.tls_enabled,
            allow_private_hosts: config.fetch_allow_private_hosts,
            imap_allowed_ports: crate::config::parse_ports(&config.fetch_allowed_ports),
        })
    }

    /// The SMTP login for a mailbox login to `imap` with `email`/`password`:
    /// the configured SMTP server (SMTP_HOST) when `imap` is the configured
    /// IMAP server, else `own_smtp`, the server that login signed in with.
    /// `None` when neither is known: the password is never sent to the
    /// configured server on behalf of a login for another one.
    async fn smtp_login(
        &self,
        config: &AppConfig,
        imap: &ServerEndpoint,
        own_smtp: Option<&ServerEndpoint>,
        email: &str,
        password: &str,
    ) -> Result<Option<SmtpCredentials>, crate::error::AppError> {
        let (host, port, tls) = if is_configured_imap(config, imap) {
            let Some(host) = config.smtp_host.clone() else { return Ok(None) };
            (host, config.smtp_port, config.tls_enabled)
        } else {
            let Some(own) = own_smtp.filter(|s| !s.host.trim().is_empty()) else { return Ok(None) };
            (own.host.clone(), own.port, own.tls)
        };
        let configured_smtp = config.is_configured_smtp(&host, port, tls);
        let mut creds = SmtpCredentials {
            connect_host: if configured_smtp {
                self.smtp_connect_host.clone()
            } else {
                self.smtp_connect_host_for(&host, port, tls).to_string()
            },
            connect_hosts: Vec::new(),
            tls_params: if configured_smtp {
                self.smtp_tls_params.clone()
            } else {
                self.smtp_tls_params_for(&host, port, tls)
            },
            host: host.clone(),
            port,
            tls,
            email: email.to_string(),
            password: password.to_string(),
            starttls: None,
            xoauth2: false,
        };
        if !configured_smtp {
            if !tls {
                return Err(crate::error::AppError::BadRequest(
                    "Only encrypted (TLS) connections can be used to another mail server".to_string(),
                ));
            }
            let addrs = crate::smtp::identity::check_server(&host, port, config.fetch_allow_private_hosts).await?;
            crate::smtp::identity::pin(&mut creds, addrs.as_deref())?;
        }
        Ok(Some(creds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use std::io::Write;

    fn base_config() -> AppConfig {
        AppConfig {
            imap_host: Some("mail.example.com".to_string()),
            smtp_host: Some("mail.example.com".to_string()),
            ..AppConfig::test_defaults()
        }
    }

    #[test]
    fn connect_host_defaults_to_imap_host() {
        let t = MailTransport::from_config(&base_config());
        assert_eq!(t.imap_connect_host, "mail.example.com");
        assert_eq!(t.smtp_connect_host, "mail.example.com");
    }

    #[test]
    fn connect_host_override_takes_precedence() {
        let mut config = base_config();
        config.imap_connect_host = Some("127.0.0.1".to_string());
        config.smtp_connect_host = Some("127.0.0.1".to_string());
        let t = MailTransport::from_config(&config);
        assert_eq!(t.imap_connect_host, "127.0.0.1");
        assert_eq!(t.smtp_connect_host, "127.0.0.1");
    }

    #[tokio::test]
    async fn connect_override_is_only_for_the_configured_server() {
        let mut config = base_config();
        config.imap_connect_host = Some("127.0.0.1".to_string());
        config.smtp_connect_host = Some("127.0.0.2".to_string());
        config.fetch_allow_private_hosts = true;
        config.fetch_allowed_ports = format!("{},{}", config.imap_port, config.imap_port.wrapping_add(1).max(1));
        let t = MailTransport::from_config(&config);
        let (ip, itls) = (config.imap_port, config.tls_enabled);
        let (sp, stls) = (config.smtp_port, config.tls_enabled);
        let host = |target: crate::imap::connection::ConnectTarget| match target {
            crate::imap::connection::ConnectTarget::Host(h) => h,
            crate::imap::connection::ConnectTarget::Addrs(_) => panic!("expected a host"),
        };
        assert_eq!(host(t.imap_connect_target("MAIL.example.com.", ip, itls).await.unwrap()), "127.0.0.1");
        assert_eq!(host(t.imap_connect_target("imap.other.example", ip, itls).await.unwrap()), "imap.other.example");
        // Another port or TLS setting on the same host is another server.
        assert_eq!(host(t.imap_connect_target("mail.example.com", ip.wrapping_add(1).max(1), itls).await.unwrap()), "mail.example.com");
        assert_eq!(host(t.imap_connect_target("mail.example.com", ip, !itls).await.unwrap()), "mail.example.com");
        assert_eq!(t.smtp_connect_host_for("mail.example.com", sp, stls), "127.0.0.2");
        assert_eq!(t.smtp_connect_host_for("smtp.other.example", sp, stls), "smtp.other.example");
        assert_eq!(t.smtp_connect_host_for("mail.example.com", sp, !stls), "mail.example.com");
        assert!(t.smtp_tls_params_for("mail.example.com", sp, stls).is_some());
        assert!(t.smtp_tls_params_for("smtp.other.example", sp, stls).is_none());
        // No configured server: every login connects to its own host.
        config.imap_host = None;
        config.smtp_host = None;
        let t = MailTransport::from_config(&config);
        assert_eq!(host(t.imap_connect_target("imap.own.example", ip, itls).await.unwrap()), "imap.own.example");
        assert_eq!(t.smtp_connect_host_for("smtp.own.example", sp, stls), "smtp.own.example");
    }

    #[tokio::test]
    async fn custom_imap_target_is_checked_pinned_and_refuses_other_ports() {
        let mut config = base_config();
        config.imap_host = Some("127.0.0.1".to_string());
        config.imap_connect_host = Some("127.0.0.1".to_string());
        config.fetch_allowed_ports = config.imap_port.to_string();
        let t = MailTransport::from_config(&config);
        // The configured server uses its configured connect address without
        // resolving it again.
        assert!(matches!(
            t.imap_connect_target("127.0.0.1", config.imap_port, config.tls_enabled).await.unwrap(),
            crate::imap::connection::ConnectTarget::Host(_)
        ));
        // Another port of the same host is a custom server: it is resolved and
        // checked, never sent to the configured address.
        let other_port = config.imap_port.wrapping_add(1).max(1);
        assert_eq!(
            t.imap_connect_target("127.0.0.1", other_port, config.tls_enabled).await.unwrap_err(),
            crate::net_guard::ServerCheckError::PortNotAllowed(other_port)
        );
        config.fetch_allowed_ports = format!("{},{}", config.imap_port, other_port);
        let t = MailTransport::from_config(&config);
        assert_eq!(
            t.imap_connect_target("127.0.0.1", other_port, config.tls_enabled).await.unwrap_err(),
            crate::net_guard::ServerCheckError::PrivateHost
        );
        // Public hosts are pinned to the whole checked address list.
        config.fetch_allowed_ports = "993".to_string();
        let t = MailTransport::from_config(&config);
        match t.imap_connect_target("8.8.8.8", 993, true).await.unwrap() {
            crate::imap::connection::ConnectTarget::Addrs(addrs) => {
                assert!(!addrs.is_empty());
                assert!(addrs.iter().all(|a| a.port() == 993));
                assert!(addrs.iter().any(|a| a.ip().to_string() == "8.8.8.8"));
            }
            _ => panic!("checked custom server must pin its addresses"),
        }
    }

    #[tokio::test]
    async fn smtp_login_follows_the_server_signed_in_to() {
        let mut config = base_config();
        config.fetch_allow_private_hosts = true;
        let t = MailTransport::from_config(&config);
        let ep = |h: &str, port: u16| ServerEndpoint { host: h.into(), port, tls: true };
        let configured = ep("mail.example.com", config.imap_port);
        let own_smtp = ep("smtp.own.example", 465);
        // The configured server: the configured SMTP host.
        let c = t.smtp_login(&config, &configured, Some(&own_smtp), "a@x", "pw").await.unwrap().unwrap();
        assert_eq!((c.host.as_str(), c.connect_host.as_str()), ("mail.example.com", "mail.example.com"));
        // Another server: its own SMTP host, never the configured one.
        let other = ep("imap.own.example", 993);
        let c = t.smtp_login(&config, &other, Some(&own_smtp), "a@x", "pw").await.unwrap().unwrap();
        assert_eq!((c.host.as_str(), c.connect_host.as_str(), c.port), ("smtp.own.example", "smtp.own.example", 465));
        assert!(c.tls_params.is_none());
        assert!(t.smtp_login(&config, &other, None, "a@x", "pw").await.unwrap().is_none(), "unknown SMTP: nothing");
        // Same host on another port is another server too.
        assert!(t.smtp_login(&config, &ep("mail.example.com", 143), None, "a@x", "pw").await.unwrap().is_none());
    }

    #[test]
    fn no_smtp_host_gives_none_tls_params() {
        let mut config = base_config();
        config.smtp_host = None;
        let t = MailTransport::from_config(&config);
        assert!(t.smtp_tls_params.is_none());
    }

    #[test]
    fn smtp_host_set_gives_some_tls_params() {
        let t = MailTransport::from_config(&base_config());
        assert!(t.smtp_tls_params.is_some());
    }

    #[test]
    fn missing_cert_path_does_not_panic() {
        let mut config = base_config();
        config.tls_ca_cert_path = Some("/nonexistent/cert.pem".to_string());
        // Should not panic, falls back gracefully
        let t = MailTransport::from_config(&config);
        // SMTP params still built (without the extra cert)
        assert!(t.smtp_tls_params.is_some());
    }

    #[test]
    fn invalid_cert_content_does_not_panic() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        writeln!(file, "this is not a pem certificate").unwrap();
        let mut config = base_config();
        config.tls_ca_cert_path = Some(file.path().to_str().unwrap().to_string());
        // Should not panic
        let _ = MailTransport::from_config(&config);
    }
}

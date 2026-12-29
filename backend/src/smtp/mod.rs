//! SMTP: the client, its errors and the message types are rave-mail's
//! (`crates/mail`); the identities' own outgoing servers stay here.

pub use rave_mail::smtp::{client, error, types};
pub mod identity;

#[cfg(test)]
mod tests {
    use super::client::{SmtpCredentials, SmtpError, resolved_credentials};

    /// The server's SSO hook (installed by `auth::oidc::init`) reaches the
    /// SMTP client: without the runtime a marker is an outage, not a wrong password.
    #[tokio::test]
    async fn sso_mailbox_outage_is_a_connection_error_not_a_wrong_password() {
        let dir = tempfile::tempdir().unwrap();
        let config: crate::config::AppConfig = figment::Figment::new()
            .merge(("data_dir", dir.path().to_string_lossy().to_string()))
            .extract()
            .unwrap();
        let _ = crate::auth::oidc::init(&config);
        let marker = crate::auth::oidc::encode_mail_secret("example", "https://idp.example", "alice-sub").unwrap();
        let c = SmtpCredentials {
            host: "smtp.example.com".into(),
            connect_host: "127.0.0.1".into(),
            connect_hosts: Vec::new(),
            port: 587,
            tls: false,
            email: "user".into(),
            password: marker,
            tls_params: None,
            starttls: None,
            xoauth2: false,
            jmap: None,
        };
        let err = resolved_credentials(&c).await.unwrap_err();
        assert!(matches!(err, SmtpError::ConnectionFailed(_)), "{err}");
    }
}

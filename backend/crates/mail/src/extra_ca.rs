//! `TLS_CA_CERT_PATH` as an extra trusted root for connections to other
//! servers: other accounts (fetch IMAP) and identities sending through
//! another SMTP server. It is trusted in addition to the system roots, and the
//! host name is still verified, so a self-signed server (a local Proton Mail
//! Bridge, a LAN mail server) can be used without turning certificate checks
//! off. The main mailbox connection loads the same file in
//! [`crate::mail_transport::MailTransport`].

use std::sync::{Arc, OnceLock};

use lettre::transport::smtp::client::TlsParameters;

/// The certificates of a PEM file to trust: one certificate or a bundle
/// (several `BEGIN CERTIFICATE` blocks, e.g. an intermediate and its root).
pub struct ExtraCa {
    /// Each certificate's own PEM block (lettre parses one at a time).
    pems: Vec<Vec<u8>>,
    certs: Vec<native_tls::Certificate>,
}

impl std::fmt::Debug for ExtraCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ExtraCa({} certificates)", self.certs.len())
    }
}

/// The `CERTIFICATE` blocks of a PEM file, each with its BEGIN and END
/// lines; other blocks (a key put in the same file) and text between them
/// are skipped.
fn certificate_blocks(pem: &[u8]) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let text = String::from_utf8_lossy(pem);
    let mut blocks = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find(BEGIN) {
        let Some(len) = rest[start..].find(END) else { break };
        let end = start + len + END.len();
        blocks.push(format!("{}\n", &rest[start..end]).into_bytes());
        rest = &rest[end..];
    }
    blocks
}

impl ExtraCa {
    pub fn from_pem(pem: &[u8]) -> Result<Self, String> {
        let pems = certificate_blocks(pem);
        if pems.is_empty() {
            return Err("no certificate (-----BEGIN CERTIFICATE-----) in the file".to_string());
        }
        let mut certs = Vec::with_capacity(pems.len());
        for (i, block) in pems.iter().enumerate() {
            let n = i + 1;
            certs.push(native_tls::Certificate::from_pem(block).map_err(|e| format!("certificate {n}: {e}"))?);
            // lettre has its own certificate type; make sure it reads each one too.
            lettre::transport::smtp::client::Certificate::from_pem(block).map_err(|e| format!("certificate {n}: {e}"))?;
        }
        Ok(Self { pems, certs })
    }

    /// Read and parse the file. Missing or invalid: a warning, and `None`
    /// (system roots only).
    pub fn load(path: Option<&str>) -> Option<Self> {
        let path = path?;
        match std::fs::read(path) {
            Ok(pem) => match Self::from_pem(&pem) {
                Ok(ca) => {
                    tracing::info!(%path, certificates = ca.count(), "TLS_CA_CERT_PATH loaded");
                    Some(ca)
                }
                Err(e) => {
                    tracing::warn!(%path, error = %e, "TLS_CA_CERT_PATH cert is invalid, falling back to system roots");
                    None
                }
            },
            Err(e) => {
                tracing::warn!(%path, error = %e, "Cannot read TLS_CA_CERT_PATH, falling back to system roots");
                None
            }
        }
    }

    /// How many certificates the file held.
    pub fn count(&self) -> usize {
        self.certs.len()
    }

    pub fn lettre_certs(&self) -> Vec<lettre::transport::smtp::client::Certificate> {
        self.pems
            .iter()
            // Checked in from_pem.
            .map(|pem| lettre::transport::smtp::client::Certificate::from_pem(pem).expect("parsed before"))
            .collect()
    }

    /// The certificates for a reqwest client (JMAP accounts, `fetch::jmap`).
    pub fn reqwest_certs(&self) -> Vec<reqwest::Certificate> {
        // Each block parsed in from_pem already; one reqwest cannot read is left out.
        self.pems.iter().filter_map(|pem| reqwest::Certificate::from_pem(pem).ok()).collect()
    }

    /// Trust these certificates in a native-tls connector.
    pub fn add_to(&self, builder: &mut native_tls::TlsConnectorBuilder) {
        for cert in &self.certs {
            builder.add_root_certificate(cert.clone());
        }
    }
}

static GLOBAL: OnceLock<Option<Arc<ExtraCa>>> = OnceLock::new();

/// Load `TLS_CA_CERT_PATH` once at startup.
pub fn init(path: Option<&str>) {
    let ca = ExtraCa::load(path).map(Arc::new);
    if ca.is_some() {
        tracing::info!("TLS_CA_CERT_PATH is also trusted for other accounts and their SMTP servers");
    }
    let _ = GLOBAL.set(ca);
}

/// The certificate loaded by [`init`], if any.
pub fn global() -> Option<Arc<ExtraCa>> {
    GLOBAL.get().cloned().flatten()
}

/// An IMAP TLS connector: system roots plus `ca`, strict checks.
pub fn imap_connector(ca: Option<&ExtraCa>) -> async_native_tls::TlsConnector {
    let mut builder = native_tls::TlsConnector::builder();
    if let Some(ca) = ca {
        ca.add_to(&mut builder);
    }
    builder.into()
}

/// SMTP TLS parameters for `host`: system roots plus `ca`, strict checks.
pub fn smtp_params(ca: Option<&ExtraCa>, host: &str) -> Result<TlsParameters, lettre::transport::smtp::Error> {
    let mut builder = TlsParameters::builder(host.to_string());
    if let Some(ca) = ca {
        for cert in ca.lettre_certs() {
            builder = builder.add_root_certificate(cert);
        }
    }
    builder.build_native()
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_cert {
    //! A self-signed certificate for 127.0.0.1 only (EC P-256, valid until
    //! 2126), standing in for a server like Proton Mail Bridge.

    pub const CERT: &str = include_str!("../testdata/self_signed_cert.pem");
    pub const KEY: &str = include_str!("../testdata/self_signed_key.pem");
    /// Another self-signed certificate, for bundles.
    pub const OTHER: &str = include_str!("../testdata/other_ca_cert.pem");

    pub fn acceptor() -> async_native_tls::TlsAcceptor {
        let id = native_tls::Identity::from_pkcs8(CERT.as_bytes(), KEY.as_bytes()).unwrap();
        native_tls::TlsAcceptor::new(id).unwrap().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_pem_and_refuses_junk() {
        assert!(ExtraCa::from_pem(test_cert::CERT.as_bytes()).is_ok());
        assert!(ExtraCa::from_pem(b"not a certificate").is_err());
        assert!(ExtraCa::load(Some("/nonexistent/cert.pem")).is_none());
        assert!(ExtraCa::load(None).is_none());
    }

    #[test]
    fn smtp_params_build_with_and_without_the_ca() {
        let ca = ExtraCa::from_pem(test_cert::CERT.as_bytes()).unwrap();
        assert!(smtp_params(Some(&ca), "127.0.0.1").is_ok());
        assert!(smtp_params(None, "smtp.example.com").is_ok());
    }

    /// A bundle is read whole: before, only its first certificate was
    /// trusted, so a server signed by the second one failed.
    #[tokio::test]
    async fn every_certificate_of_a_bundle_is_trusted() {
        let bundle = format!("# intermediate\n{}\n# root\n{}", test_cert::OTHER, test_cert::CERT);
        let ca = ExtraCa::from_pem(bundle.as_bytes()).unwrap();
        assert_eq!(ca.count(), 2);
        assert_eq!(ca.lettre_certs().len(), 2);
        assert!(smtp_params(Some(&ca), "127.0.0.1").is_ok());

        // The server's certificate is the bundle's second.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let _ = test_cert::acceptor().accept(sock).await;
                });
            }
        });
        let handshake = |ca: Option<ExtraCa>| async move {
            let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            imap_connector(ca.as_ref()).connect("127.0.0.1", tcp).await.is_ok()
        };
        assert!(handshake(Some(ca)).await, "trusted through the bundle's second certificate");
        let first_only = ExtraCa::from_pem(test_cert::OTHER.as_bytes()).unwrap();
        assert!(!handshake(Some(first_only)).await, "not without it");
    }

    #[test]
    fn a_file_without_certificates_is_refused() {
        let key_only = "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n";
        assert!(ExtraCa::from_pem(key_only.as_bytes()).is_err());
        // A key next to the certificate is skipped.
        let with_key = format!("{key_only}{}", test_cert::CERT);
        assert_eq!(ExtraCa::from_pem(with_key.as_bytes()).unwrap().count(), 1);
    }
}

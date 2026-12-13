//! Rind TLS and endpoint keys for Noq, with installed rustls provider precedence.
//!
//! Pass [`crate::crypto::endpoint_config`] to `noq::Endpoint::new`, and use
//! [`crate::crypto::server_config`] instead of `noq::ServerConfig::with_crypto`.

use std::sync::Arc;

use rustls::crypto::hash::{self, HashAlgorithm};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use thiserror::Error;

mod keys;
pub use keys::{ResetKey, TokenKey};

/// A shared reference to a crypto provider.
pub type Provider = Arc<CryptoProvider>;

/// An error constructing QUIC cryptography.
#[derive(Clone, Debug, Error)]
#[non_exhaustive]
pub enum ConfigError {
    /// The system random source failed.
    #[error("system random source failed")]
    Random,
    /// The provider lacks the QUIC AES-128-GCM-SHA256 initial suite.
    #[error("provider has no QUIC AES-128-GCM-SHA256 initial cipher suite")]
    NoInitialCipherSuite,
}

/// Returns the installed process provider, otherwise rind.
pub fn default_provider() -> Provider {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rind_rustls::default_provider()))
}

/// Creates endpoint configuration with a fresh rind stateless-reset key.
pub fn endpoint_config() -> Result<noq::EndpointConfig, ConfigError> {
    let mut secret = [0; 64];
    rind::rand::fill(&mut secret).map_err(|_| ConfigError::Random)?;
    Ok(noq::EndpointConfig::new(Arc::new(ResetKey::new(&secret))))
}

/// Creates server configuration with a fresh rind handshake-token key.
pub fn server_config(
    crypto: Arc<dyn noq::crypto::ServerConfig>,
) -> Result<noq::ServerConfig, ConfigError> {
    let mut secret = [0; 64];
    rind::rand::fill(&mut secret).map_err(|_| ConfigError::Random)?;
    Ok(noq::ServerConfig::new(
        crypto,
        Arc::new(TokenKey::new(&secret)),
    ))
}

/// Computes the SHA-256 hash of a certificate using the provided crypto provider.
pub fn sha256(
    provider: &Provider,
    cert: &CertificateDer<'_>,
) -> Result<hash::Output, rustls::Error> {
    let hash_provider = provider.cipher_suites.iter().find_map(|suite| {
        let hash_provider = suite.tls13()?.common.hash_provider;
        (hash_provider.algorithm() == HashAlgorithm::SHA256).then_some(hash_provider)
    });
    Ok(hash_provider
        .ok_or_else(|| rustls::Error::General("provider has no SHA-256 hash".into()))?
        .hash(cert))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_provider_wins_and_needs_initial_suite() {
        // Isolate the process-wide provider from every other test in this binary.
        const CHILD: &str = "WEB_TRANSPORT_NOQ_PROVIDER_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "crypto::tests::installed_provider_wins_and_needs_initial_suite",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }
        // Without AES-128-GCM-SHA256, Noq would panic on connect; the builders refuse it instead.
        let mut provider = rustls::crypto::aws_lc_rs::default_provider();
        provider
            .cipher_suites
            .retain(|s| s.suite() == rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256);
        provider
            .install_default()
            .expect("only this test installs a provider");
        let provider = CryptoProvider::get_default().unwrap().clone();
        assert!(Arc::ptr_eq(&default_provider(), &provider));
        assert!(matches!(
            crate::ClientBuilder::new()
                .dangerous()
                .with_no_certificate_verification(),
            Err(crate::ClientError::Crypto(
                ConfigError::NoInitialCipherSuite
            ))
        ));
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
        assert!(matches!(
            crate::ServerBuilder::new()
                .with_addr((std::net::Ipv4Addr::LOCALHOST, 0).into())
                .with_certificate(vec![cert.cert.der().clone()], key.into()),
            Err(crate::ServerError::Crypto(
                ConfigError::NoInitialCipherSuite
            ))
        ));
    }
}

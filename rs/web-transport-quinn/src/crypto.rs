//! Provider-neutral Quinn TLS over rustls, with rind for Retry and endpoint keys.
//!
//! Use [`crate::crypto::QuicClientConfig`] and [`crate::crypto::QuicServerConfig`] in place of Quinn's
//! `crypto::rustls` types, [`crate::crypto::endpoint_config`] with `quinn::Endpoint::new`, and
//! [`crate::crypto::server_config`] in place of `quinn::ServerConfig::with_crypto`.

use std::sync::Arc;

use rustls::crypto::hash::{self, HashAlgorithm};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::CertificateDer;
use thiserror::Error;

mod session;
pub use session::{HandshakeData, QuicClientConfig, QuicServerConfig};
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
    /// The TLS configuration is invalid for QUIC.
    #[error("invalid QUIC TLS configuration: {0}")]
    Tls(#[from] rustls::Error),
}

/// Returns the installed process provider, otherwise rind.
pub fn default_provider() -> Provider {
    CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rind_rustls::default_provider()))
}

/// Creates endpoint configuration with a fresh rind stateless-reset key.
pub fn endpoint_config() -> Result<quinn::EndpointConfig, ConfigError> {
    let mut secret = [0; 64];
    rind::rand::fill(&mut secret).map_err(|_| ConfigError::Random)?;
    Ok(quinn::EndpointConfig::new(Arc::new(ResetKey::new(&secret))))
}

/// Creates server configuration with a fresh rind handshake-token key.
pub fn server_config(
    crypto: Arc<dyn quinn::crypto::ServerConfig>,
) -> Result<quinn::ServerConfig, ConfigError> {
    let mut secret = [0; 64];
    rind::rand::fill(&mut secret).map_err(|_| ConfigError::Random)?;
    Ok(quinn::ServerConfig::new(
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
    fn installed_provider_wins() {
        // Isolate the process-wide provider from every other test in this binary.
        const CHILD: &str = "WEB_TRANSPORT_QUINN_PROVIDER_TEST_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "crypto::tests::installed_provider_wins"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        }
        rustls::crypto::aws_lc_rs::default_provider()
            .install_default()
            .expect("only this test installs a provider");
        let provider = CryptoProvider::get_default().unwrap().clone();
        assert!(Arc::ptr_eq(&default_provider(), &provider));
    }
}

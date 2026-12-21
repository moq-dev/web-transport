//! TLS provider selection for caller-created iroh endpoints.
//!
//! ```no_run
//! use web_transport_iroh::{Client, crypto, iroh::{Endpoint, endpoint::presets}};
//!
//! # async fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let endpoint = Endpoint::builder(presets::Empty)
//!     .crypto_provider(crypto::default_provider())
//!     .bind()
//!     .await?;
//! let client = Client::new(endpoint);
//! # client.close().await;
//! # Ok(())
//! # }
//! ```
//!
//! iroh seals Retry tokens with a 32-byte key under the first TLS 1.3 suite.
//! Custom providers need a 32-byte suite for Retry and AES-128-GCM for QUIC Initial.

use std::sync::Arc;

use rustls::{CipherSuite, crypto::CryptoProvider};

/// Use the process provider or rind, preferring AES-256-GCM over AES-128-GCM for iroh.
pub fn default_provider() -> Arc<CryptoProvider> {
    let base = CryptoProvider::get_default()
        .cloned()
        .unwrap_or_else(|| Arc::new(rind_rustls::default_provider()));
    let a = base
        .cipher_suites
        .iter()
        .position(|s| s.suite() == CipherSuite::TLS13_AES_256_GCM_SHA384);
    let b = base
        .cipher_suites
        .iter()
        .position(|s| s.suite() == CipherSuite::TLS13_AES_128_GCM_SHA256);
    if let (Some(a), Some(b)) = (a, b)
        && b < a
    {
        let mut p = (*base).clone();
        p.cipher_suites.swap(a, b);
        return Arc::new(p);
    }
    base
}

#[cfg(test)]
pub(crate) fn endpoint() -> iroh::endpoint::Builder {
    iroh::Endpoint::builder(iroh::endpoint::presets::Empty).crypto_provider(default_provider())
}

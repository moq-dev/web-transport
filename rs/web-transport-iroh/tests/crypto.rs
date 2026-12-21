use std::sync::Arc;

use rustls::crypto::CryptoProvider;
use web_transport_iroh::crypto;

// This integration test has its own process so installing a provider cannot
// change the provider used by the transport tests.
#[test]
fn provider_selection() {
    assert!(CryptoProvider::get_default().is_none());
    let fallback = crypto::default_provider();
    assert!(CryptoProvider::get_default().is_none());
    let rind = rind_rustls::default_provider();
    let aes256 = fallback
        .cipher_suites
        .iter()
        .position(|suite| suite.suite() == rustls::CipherSuite::TLS13_AES_256_GCM_SHA384);
    let aes128 = fallback
        .cipher_suites
        .iter()
        .position(|suite| suite.suite() == rustls::CipherSuite::TLS13_AES_128_GCM_SHA256);
    if let (Some(aes256), Some(aes128)) = (aes256, aes128) {
        assert!(aes256 < aes128);
    }
    assert_eq!(fallback.cipher_suites.len(), rind.cipher_suites.len());

    let mut installed = (*fallback).clone();
    installed.cipher_suites = vec![rind_rustls::cipher_suite::TLS13_CHACHA20_POLY1305_SHA256];
    installed.install_default().unwrap();
    assert!(Arc::ptr_eq(
        &crypto::default_provider(),
        CryptoProvider::get_default().unwrap()
    ));
}

# Examples

## Echo

A simple [server](echo-server.rs) and [client](echo-client.rs).
The advanced [server](echo-server-advanced.rs) and [client](echo-client-advanced.rs) construct the QUIC connection manually.

QUIC requires TLS, so first generate a short-lived certificate. From the repository root:

-   Generate a certificate: `dev/setup`
-   Run the Rust server: `cargo run -p web-transport-quinn --example echo-server -- --tls-cert dev/localhost.crt --tls-key dev/localhost.key`
-   Run the Rust client: `cargo run -p web-transport-quinn --example echo-client -- --tls-cert dev/localhost.crt`

Rerun `dev/setup` once the certificate expires after 10 days.

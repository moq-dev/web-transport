//! UniFFI bindings for [`web_transport_quinn`].
//!
//! Swift, Kotlin, and Python clients and servers share a Tokio runtime
//! that drives their sessions and streams.

#![warn(missing_docs)]

#[cfg(target_os = "android")]
mod android;
pub mod client;
pub mod error;
mod ffi;
pub mod recv_stream;
pub mod send_stream;
pub mod server;
pub mod session;

uniffi::setup_scaffolding!("web_transport");

#[cfg(test)]
mod test;

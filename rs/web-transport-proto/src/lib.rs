//! Wire types and codecs for WebTransport over HTTP/3 and QUIC.

#![warn(missing_docs)]

mod capsule;
mod connect;
mod error;
mod frame;
mod settings;
mod stream;
mod varint;

pub use capsule::*;
pub use connect::*;
pub use error::*;
pub use frame::*;
pub use settings::*;
pub use stream::*;
pub use varint::*;

pub use http;

mod huffman;
mod qpack;

// Compile the README examples as doctests so they track the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod handshake;

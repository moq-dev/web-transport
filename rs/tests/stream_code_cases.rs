// The first GREASE hole is just before the encoding of application code 30.
pub const HTTP3: &[(u64, Option<u32>)] = &[
    (0x52e4_a40f_a8db, Some(0)),
    (0x52e4_a40f_a8fa, Some(30)),
    (0x10c, None),            // H3_REQUEST_CANCELLED
    (0x21, None),             // GREASE outside the WebTransport range
    (0x52e4_a40f_a8f9, None), // GREASE inside the range
];

// Unknown wire codes must remain errors without masquerading as an
// application code or a session close on the generic interface.
pub fn check_error(err: &impl web_transport_trait::Error, expected: Option<u32>) {
    assert_eq!(err.stream_error(), expected, "{err:?}");
    assert_eq!(err.session_error(), None, "{err:?}");
}

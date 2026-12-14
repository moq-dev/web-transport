// The first GREASE hole is just before the encoding of application code 30.
pub const HTTP3: &[(u64, Option<u32>)] = &[
    (0x52e4_a40f_a8db, Some(0)),
    (0x52e4_a40f_a8fa, Some(30)),
    (0x10c, None),            // H3_REQUEST_CANCELLED
    (0x21, None),             // GREASE outside the WebTransport range
    (0x52e4_a40f_a8f9, None), // GREASE inside the range
];

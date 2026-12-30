use super::{ClipboardError, MAX_TEXT_BYTES, encode};

fn decode(units: &[u16], limit: usize) -> Result<String, ClipboardError> {
    super::decode(units.iter().copied(), limit)
}

#[test]
fn decoding_never_reads_past_nul_or_the_scan_budget() {
    let padding = || std::iter::from_fn(|| panic!("read past the permitted prefix"));
    let valid = [65, 0].into_iter().chain(padding());
    assert_eq!(super::decode(valid, 16).unwrap(), "A");
    let malformed = [0xd800, 0].into_iter().chain(padding());
    assert_eq!(
        super::decode(malformed, 16),
        Err(ClipboardError::InvalidText)
    );
    let oversized = [65, 66, 67].into_iter().chain(padding());
    assert_eq!(
        super::decode(oversized, 2),
        Err(ClipboardError::TooManyBytes { limit: 2 })
    );
}

#[test]
fn export_writes_a_single_terminator_and_windows_line_endings() {
    let source = "Я\nא\u{5b7}ב\r\n日本語\r👩‍💻\te\u{301}";
    let windows = "Я\r\nא\u{5b7}ב\r\n日本語\r\n👩‍💻\te\u{301}";
    let units = encode(source, windows.len()).unwrap();
    assert_eq!(units, windows.encode_utf16().chain([0]).collect::<Vec<_>>());
    assert_eq!(decode(&units, windows.len()).unwrap(), windows);
    assert_eq!(encode(windows, windows.len()).unwrap(), units);
    assert_eq!(encode("", 0).unwrap(), [0]);
    assert_eq!(decode(&[0], 0).unwrap(), "");
}

#[test]
fn invalid_or_incomplete_text_is_never_repaired_or_truncated() {
    use ClipboardError::InvalidText;
    assert_eq!(encode("a\0b", 3), Err(InvalidText));
    for malformed in [
        &[][..],
        &[65],
        &[0xd800, 0],
        &[0xdc00, 0],
        &[0xd800, 65, 0],
        &[0xd800, 0xd800, 0xdc00, 0],
    ] {
        assert_eq!(decode(malformed, 16), Err(InvalidText));
    }
    // The global allocation can have slack after the first terminator.
    assert_eq!(decode(&[65, 0, 0xdc00, 0], 1).unwrap(), "A");
    assert_eq!(decode(&[0, 0xdc00], 0).unwrap(), "");
}

#[test]
fn budgets_count_utf8_bytes_and_crlf_before_editor_normalization() {
    use ClipboardError::TooManyBytes;
    assert_eq!(encode("a\n", 2), Err(TooManyBytes { limit: 2 }));
    assert_eq!(encode("a\r\n", 2), Err(TooManyBytes { limit: 2 }));
    assert_eq!(encode("Я", 1), Err(TooManyBytes { limit: 1 }));
    assert_eq!(decode(&[65, 0], 0), Err(TooManyBytes { limit: 0 }));
    let rocket = [0xd83d, 0xde80, 0];
    assert_eq!(decode(&rocket, 3), Err(TooManyBytes { limit: 3 }));
    assert_eq!(decode(&rocket, 4).unwrap(), "🚀");
    let full = "я".repeat(MAX_TEXT_BYTES / 2);
    let units = encode(&full, MAX_TEXT_BYTES).unwrap();
    assert_eq!(decode(&units, MAX_TEXT_BYTES).unwrap(), full);
    let too_large = ClipboardError::TooManyBytes {
        limit: MAX_TEXT_BYTES,
    };
    assert_eq!(encode(&(full + "a"), MAX_TEXT_BYTES), Err(too_large));
    assert_eq!(
        decode(&vec![65; MAX_TEXT_BYTES + 1], MAX_TEXT_BYTES),
        Err(too_large)
    );
}

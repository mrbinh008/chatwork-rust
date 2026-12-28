use std::ops::Range;

/// Convert an AppKit UTF-16 range to UTF-8, rejecting ranges that split a surrogate pair.
pub(super) fn utf8_range(text: &str, location: usize, length: usize) -> Option<Range<usize>> {
    fn offset(text: &str, units: usize) -> Option<usize> {
        let mut remaining = units;
        for (byte, ch) in text.char_indices() {
            if remaining == 0 {
                return Some(byte);
            }
            remaining = remaining.checked_sub(ch.len_utf16())?;
        }
        (remaining == 0).then_some(text.len())
    }

    Some(offset(text, location)?..offset(text, location.checked_add(length)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appkit_replacement_targets_vietnamese_after_a_surrogate_pair() {
        let mut text = "🐕 tiếng Viêt".to_owned();
        let bytes = utf8_range(&text, 9, 4).unwrap();
        assert_eq!(&text[bytes.clone()], "Viêt");
        text.replace_range(bytes, "Việt");
        assert_eq!(text, "🐕 tiếng Việt");
        assert_eq!(utf8_range(&text, 1, 2), None);
        assert_eq!(utf8_range(&text, 0, usize::MAX), None);
    }
}

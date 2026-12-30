//! Packets of the GDB remote protocol: `$text#checksum`.

/// For texts without `$`, `#`, `}` and `*`.
pub fn packet(text: &str) -> Vec<u8> {
    format!("${text}#{:02x}", checksum(text.as_bytes())).into_bytes()
}

fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |sum, byte| sum.wrapping_add(*byte))
}

/// Returns the first packet and the number of bytes used.
pub fn parse(bytes: &[u8]) -> Option<(String, usize)> {
    let start = bytes.iter().position(|b| *b == b'$')?;
    let length = bytes[start..].iter().position(|b| *b == b'#')?;
    let end = start + length;
    if bytes.len() < end + 3 {
        return None;
    }
    let text = expand(&bytes[start + 1..end]);
    Some((String::from_utf8_lossy(&text).into_owned(), end + 3))
}

/// `0*` with a count character stands for many equal characters.
fn expand(text: &[u8]) -> Vec<u8> {
    let mut expanded = Vec::with_capacity(text.len());
    let mut bytes = text.iter();
    while let Some(&byte) = bytes.next() {
        match (byte, expanded.last().copied()) {
            (b'*', Some(last)) => {
                let count = bytes.next().map_or(0, |count| count.saturating_sub(29));
                expanded.extend(std::iter::repeat_n(last, count.into()));
            }
            _ => expanded.push(byte),
        }
    }
    expanded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_packets_in_the_stream() {
        assert_eq!(parse(b"+$OK#9a+"), Some(("OK".into(), 7)));
        assert_eq!(parse(b"+$OK#9"), None);
        assert_eq!(parse(b"$0* #7a"), Some(("0000".into(), 7)));
        assert_eq!(checksum(b"OK"), 0x9a);
    }

    #[test]
    fn ends_a_packet_with_its_checksum() {
        assert_eq!(packet("OK"), b"$OK#9a");
    }
}

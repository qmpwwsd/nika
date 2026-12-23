//! Base64 with the standard alphabet and padding, written with the standard library only.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `bytes` as base64 with padding.
#[must_use]
pub fn encode(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let mut group = [0; 4];
        group[1..=chunk.len()].copy_from_slice(chunk);
        let group = u32::from_be_bytes(group);
        // A chunk of `n` bytes is `n + 1` characters and padding to 4.
        for at in 0..4 {
            if at <= chunk.len() {
                let six = (group >> (18 - 6 * at)) & 63;
                text.push(char::from(ALPHABET[six as usize]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

/// The bytes of `text`; `None` for a length that is no multiple of 4, for a character outside the
/// alphabet and for a `=` anywhere but at the end, as the last one or two characters. Spare bits
/// that are not zero are accepted.
#[must_use]
pub fn decode(text: &str) -> Option<Vec<u8>> {
    let text = text.as_bytes();
    if !text.len().is_multiple_of(4) {
        return None;
    }
    let padding = text.iter().rev().take_while(|&&c| c == b'=').count();
    if padding > 2 {
        return None;
    }
    let digits = &text[..text.len() - padding];
    let mut bytes = Vec::with_capacity(digits.len() / 4 * 3 + 2);
    let (mut held, mut bits) = (0_u32, 0_u32);
    for &digit in digits {
        held = (held << 6) | u32::from(value(digit)?);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            // The low 8 bits after the shift; the older ones went out before.
            bytes.push((held >> bits).to_le_bytes()[0]);
        }
    }
    Some(bytes)
}

/// The six bits a character of the alphabet stands for.
fn value(digit: u8) -> Option<u8> {
    match digit {
        b'A'..=b'Z' => Some(digit - b'A'),
        b'a'..=b'z' => Some(digit - b'a' + 26),
        b'0'..=b'9' => Some(digit - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_round_trips_of_every_padding() {
        for n in 0..=64u8 {
            let bytes: Vec<u8> = (0..n).map(|i| i.wrapping_mul(67).wrapping_add(n)).collect();
            let text = encode(&bytes);
            assert_eq!(text.len(), bytes.len().div_ceil(3) * 4, "{n}");
            assert_eq!(decode(&text), Some(bytes), "{n}");
        }
        assert_eq!(encode(b""), "");
        assert_eq!(encode(b"f"), "Zg==");
        assert_eq!(encode(b"fo"), "Zm8=");
        assert_eq!(encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(encode(&[0xfb, 0xff, 0xbf]), "+/+/");
        assert_eq!(decode("Zg==").unwrap(), b"f");
        assert_eq!(decode("+/+/").unwrap(), [0xfb, 0xff, 0xbf]);
        // Spare bits that are not zero are accepted, as 0.x did.
        assert_eq!(decode("Zh==").unwrap(), b"f");
    }

    #[test]
    fn neg_what_is_not_base64() {
        for t in [
            "A", "AAA", "AA=A", "A===", "AA AA===", "AAA\n", "AA-_", "====", "=AAA", "AA==AAAA",
            "AA=", "AAAé",
        ] {
            assert_eq!(decode(t), None, "{t}");
        }
    }
}

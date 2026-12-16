//! The OS random source: the only place nika draws random bytes for ids, suffixes and tokens.

use std::io;

/// `N` random bytes from the OS.
///
/// # Errors
///
/// Returns the OS error when the random source cannot be read (an error code from the OS, or an
/// error of kind `Other` for a target without a source).
pub fn random_bytes<const N: usize>() -> Result<[u8; N], io::Error> {
    let mut bytes = [0_u8; N];
    getrandom::fill(&mut bytes).map_err(io::Error::from)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::random_bytes;

    #[test]
    fn pos_random_bytes_differ() {
        assert_ne!(random_bytes::<32>().unwrap(), random_bytes::<32>().unwrap());
    }

    #[test]
    fn pos_random_bytes_fill_the_whole_array() {
        // 32 zero bytes from a working source have a chance of 2^-256.
        assert_ne!(random_bytes::<32>().unwrap(), [0_u8; 32]);
        assert_eq!(random_bytes::<7>().unwrap().len(), 7);
    }

    #[test]
    fn pos_random_bytes_of_zero_length() {
        assert_eq!(random_bytes::<0>().unwrap(), [0_u8; 0]);
    }

    #[test]
    fn neg_a_source_error_becomes_an_io_error() {
        // The error `random_bytes` returns is `getrandom`'s, converted with this same `From`.
        let e = io::Error::from(getrandom::Error::UNSUPPORTED);
        assert_eq!(e.kind(), io::ErrorKind::Other);
        assert_ne!(e.to_string(), "");
    }
}

//! The exit codes of `nika`.

use nika_kernel::error::ErrorCode;

/// The command did what it was asked.
pub(crate) const OK: u8 = 0;

/// The command could not do it.
pub(crate) const RUNTIME: u8 = 1;

/// The command line asked for something that is not there.
pub(crate) const USAGE: u8 = 2;

/// The host refused what was asked.
pub(crate) const REFUSED: u8 = 3;

/// The exit code for an error the host answered with: [`REFUSED`] when the request itself is
/// refused, [`RUNTIME`] when the host cannot serve it.
pub(crate) const fn for_code(code: ErrorCode) -> u8 {
    match code {
        ErrorCode::Invalid | ErrorCode::Forbidden | ErrorCode::NotFound | ErrorCode::Conflict => {
            REFUSED
        }
        ErrorCode::RateLimited
        | ErrorCode::Unavailable
        | ErrorCode::Unsupported
        | ErrorCode::Internal => RUNTIME,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_a_request_the_host_refuses_exits_3() {
        for code in [
            ErrorCode::Invalid,
            ErrorCode::Forbidden,
            ErrorCode::NotFound,
            ErrorCode::Conflict,
        ] {
            assert_eq!(for_code(code), 3, "{code:?}");
        }
    }

    #[test]
    fn neg_a_host_that_cannot_do_it_exits_1() {
        for code in [
            ErrorCode::RateLimited,
            ErrorCode::Unavailable,
            ErrorCode::Unsupported,
            ErrorCode::Internal,
        ] {
            assert_eq!(for_code(code), 1, "{code:?}");
        }
    }
}

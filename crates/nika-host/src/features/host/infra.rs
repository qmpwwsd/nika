//! The `host` feature's port over the platform: hardening the host process.

use std::io;

use nika_platform::hardening::{self, HardeningPolicy};

use crate::features::host::domain::{Hardening, HardeningError};

/// Hardens this process with the policy that `compose` picked for the OS.
pub(crate) struct PlatformHardening(pub(crate) HardeningPolicy);

impl Hardening for PlatformHardening {
    fn apply(&self) -> Result<(), HardeningError> {
        hardening::harden_host(self.0).map_err(to_domain)
    }

    fn policy(&self) -> &'static str {
        match self.0 {
            HardeningPolicy::None => "none",
            HardeningPolicy::WindowsDacl => "windows-dacl",
        }
    }
}

/// The host's error for the platform's: its kind and its number, and nothing else.
fn to_domain(error: hardening::HardeningError) -> HardeningError {
    match error {
        hardening::HardeningError::Unsupported => HardeningError {
            kind: io::ErrorKind::Unsupported,
            code: None,
        },
        hardening::HardeningError::Os { kind, code } => HardeningError { kind, code },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pos_the_policy_that_does_nothing_hardens_the_host() {
        assert_eq!(PlatformHardening(HardeningPolicy::None).apply(), Ok(()));
    }

    // On Windows this would harden the test process itself, which cannot be taken back.
    #[cfg(not(windows))]
    #[test]
    fn neg_a_policy_of_another_os_is_unsupported() {
        assert_eq!(
            PlatformHardening(HardeningPolicy::WindowsDacl).apply(),
            Err(HardeningError {
                kind: io::ErrorKind::Unsupported,
                code: None
            })
        );
    }

    #[test]
    fn neg_a_refused_step_keeps_the_kind_and_the_number_of_its_error() {
        let refused = hardening::HardeningError::Os {
            kind: io::ErrorKind::PermissionDenied,
            code: Some(5),
        };
        assert_eq!(
            to_domain(refused),
            HardeningError {
                kind: io::ErrorKind::PermissionDenied,
                code: Some(5)
            }
        );
    }

    #[test]
    fn neg_a_refused_step_with_no_number_and_an_unsupported_policy_have_none() {
        let refused = hardening::HardeningError::Os {
            kind: io::ErrorKind::Other,
            code: None,
        };
        assert_eq!(
            to_domain(refused),
            HardeningError {
                kind: io::ErrorKind::Other,
                code: None
            }
        );
        assert_eq!(
            to_domain(hardening::HardeningError::Unsupported),
            HardeningError {
                kind: io::ErrorKind::Unsupported,
                code: None
            }
        );
    }

    /// The names the log shows; asking for one hardens nothing, on any OS.
    #[test]
    fn pos_each_policy_names_itself_for_the_log() {
        assert_eq!(PlatformHardening(HardeningPolicy::None).policy(), "none");
        assert_eq!(
            PlatformHardening(HardeningPolicy::WindowsDacl).policy(),
            "windows-dacl"
        );
    }
}

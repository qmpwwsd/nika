//! The `host` feature's port over the platform: hardening the host process.

#![cfg_attr(not(test), expect(dead_code, reason = "Part B wires it"))]

use std::io;

use nika_platform::hardening::{self, HardeningPolicy};

use crate::features::host::domain::{Hardening, HardeningError};

/// Hardens this process with the policy that `compose` picked for the OS.
pub(crate) struct PlatformHardening(pub(crate) HardeningPolicy);

impl Hardening for PlatformHardening {
    fn apply(&self) -> Result<(), HardeningError> {
        hardening::harden_host(self.0).map_err(to_domain)
    }
}

/// The host's error for the platform's.
fn to_domain(error: hardening::HardeningError) -> HardeningError {
    HardeningError(match error {
        hardening::HardeningError::Unsupported => io::ErrorKind::Unsupported,
        hardening::HardeningError::Os(kind) => kind,
    })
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
            Err(HardeningError(io::ErrorKind::Unsupported))
        );
    }

    #[test]
    fn neg_a_refused_step_keeps_the_kind_of_its_error() {
        let refused = hardening::HardeningError::Os(io::ErrorKind::PermissionDenied);
        assert_eq!(
            to_domain(refused),
            HardeningError(io::ErrorKind::PermissionDenied)
        );
        assert_eq!(
            to_domain(hardening::HardeningError::Unsupported),
            HardeningError(io::ErrorKind::Unsupported)
        );
    }
}

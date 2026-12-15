//! Process facts the host's domain code holds. The OS calls that read them live in
//! `nika-platform`; this crate has none.

/// When a process started, as the OS reports it. With the process id it names one process: an id
/// can be reused, a (id, start) pair cannot, on one machine and one boot.
///
/// The unit depends on the OS, so a value means something only on the machine and the boot that
/// produced it, and only next to values of the same OS:
///
/// - Linux: clock ticks since boot (field 22 of `/proc/<pid>/stat`, as it is).
/// - macOS: microseconds since the Unix epoch.
/// - Windows: the creation `FILETIME`, in 100 ns steps since 1601-01-01 UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProcStart(pub u64);

#[cfg(test)]
mod tests {
    use super::ProcStart;

    #[test]
    fn pos_starts_compare_by_value() {
        assert_eq!(ProcStart(7), ProcStart(7));
        assert!(ProcStart(7) < ProcStart(8));
        assert!(ProcStart(8) >= ProcStart(8));
    }

    #[test]
    fn neg_different_starts_are_not_equal() {
        assert_ne!(ProcStart(7), ProcStart(8));
        assert!(ProcStart(9) > ProcStart(8));
    }
}

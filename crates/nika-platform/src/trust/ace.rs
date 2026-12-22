//! What the entries of a Windows ACL let another user do to a file or a folder, as pure rules.
//!
//! `trust/windows.rs` reads the entries; nothing here asks the OS, so the rules are compiled and
//! tested on every OS.

/// What an entry of an ACL does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AceKind {
    /// Gives the rights of its mask.
    Allow,
    /// Takes them away.
    Deny,
    /// Another type, or an entry that could not be read: nothing is known about it.
    Unknown,
}

/// One entry of an ACL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AceFact {
    pub kind: AceKind,
    /// The SID the entry is for, in its string form.
    pub sid: String,
    pub mask: u32,
    /// The entry is only handed down to what is created below; it gives nothing here.
    pub inherit_only: bool,
}

/// The rights that let someone swap a folder above the program, or what is on the way to it:
/// `DELETE`, `WRITE_DAC`, `WRITE_OWNER`, `FILE_DELETE_CHILD` and `GENERIC_ALL`.
///
/// Adding a file (0x2) or a folder (0x4) is not among them: it swaps nothing that is there. That
/// is right for the folders above the program's folder only.
pub(crate) const FOLDER_SWAP: u32 =
    0x0001_0000 | 0x0004_0000 | 0x0008_0000 | 0x0000_0040 | 0x1000_0000;

/// [`FOLDER_SWAP`] plus `FILE_WRITE_DATA` (on a folder: add a file), `FILE_APPEND_DATA` (add a
/// folder), `FILE_WRITE_ATTRIBUTES` and `GENERIC_WRITE`: the rights judged on the program and on
/// the folder that holds it. That folder is first in an agent's `PATH`, and Windows loads a
/// program's DLLs from it, so a file added there runs as the user. `FILE_WRITE_ATTRIBUTES` is
/// enough to turn a file into a reparse point.
pub(crate) const FILE_SWAP: u32 =
    FOLDER_SWAP | 0x0000_0002 | 0x0000_0004 | 0x0000_0100 | 0x4000_0000;

/// Who may hold those rights besides the user: SYSTEM, Administrators and `TrustedInstaller`.
/// A service SID is `S-1-5-80-` and then the SHA-1 of the service name in upper case as
/// UTF-16LE, read as five little-endian `u32`.
pub(crate) const TRUSTED_SIDS: [&str; 3] = [
    "S-1-5-18",
    "S-1-5-32-544",
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
];

/// What was read from one entry of a chain.
pub(crate) struct EntryFacts {
    /// The entry is a reparse point.
    pub is_link: bool,
    /// The SID of the owner, in its string form.
    pub owner: String,
    /// `None` when the entry has no DACL, which lets everyone do everything.
    pub aces: Option<Vec<AceFact>>,
}

/// The entry is no link, its owner is in `trusted`, and it has a DACL that [`ace_verdict`]
/// agrees with.
pub(crate) fn entry_verdict(facts: &EntryFacts, trusted: &[&str], swap: u32) -> bool {
    !facts.is_link
        && trusted.contains(&facts.owner.as_str())
        && facts
            .aces
            .as_ref()
            .is_some_and(|aces| ace_verdict(aces, trusted, swap))
}

/// No entry gives a right of `swap` to a SID outside `trusted`, and every entry is of a known
/// kind. Entries that deny, or that are only handed down, give nothing.
pub(crate) fn ace_verdict(aces: &[AceFact], trusted: &[&str], swap: u32) -> bool {
    aces.iter().all(|ace| match ace.kind {
        AceKind::Unknown => false,
        AceKind::Deny => true,
        AceKind::Allow => {
            ace.inherit_only || ace.mask & swap == 0 || trusted.contains(&ace.sid.as_str())
        }
    })
}

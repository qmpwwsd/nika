//! A DACL as a list of entries, read from the bytes of an ACL, so that the DACL an object has can
//! be compared with the one `harden_host` would set by what it says.
//!
//! The parser is a pure function of bytes and is tested on every OS; the Windows code
//! (`hardening::windows`) gives it the bytes of an ACL.

/// The type of an entry that allows (`ACCESS_ALLOWED_ACE_TYPE`).
pub(super) const ALLOWED: u8 = 0;

/// The type of an entry that denies (`ACCESS_DENIED_ACE_TYPE`).
pub(super) const DENIED: u8 = 1;

/// One entry of a DACL: what it does, to which rights, for whom, and with which flags.
///
/// The flags are part of what an entry says. `INHERIT_ONLY_ACE` (`0x08`) makes the access check
/// skip the entry for the object it sits on (MS-DTYP 2.4.4.1), so a DACL whose entries all read
/// the same but for that flag lets through what the same DACL without it refuses. The entries
/// `harden_host` sets have `NO_INHERITANCE` and so flags `0`; an entry with any flag is another
/// DACL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ace {
    /// [`ALLOWED`] or [`DENIED`].
    pub(super) kind: u8,
    /// The `AceFlags` byte: inheritance bits, `INHERITED_ACE` and the audit bits.
    pub(super) flags: u8,
    /// The rights it is about.
    pub(super) mask: u32,
    /// The bytes of the SID it is for.
    pub(super) sid: Vec<u8>,
}

/// The entries of the ACL in `acl`, in the order they stand, or `None` when the bytes are no ACL
/// that holds only entries of [`ALLOWED`] and [`DENIED`]: that is not a DACL `harden_host` made.
pub(super) fn parse(acl: &[u8]) -> Option<Vec<Ace>> {
    /// The header of an ACL: revision, a spare byte, size, entry count, a spare word.
    const ACL_HEADER: usize = 8;
    /// The start of an entry before its SID: type, flags, size, mask.
    const ACE_HEADER: usize = 8;
    /// The start of a SID before its sub-authorities: revision, count, six bytes of authority.
    const SID_HEADER: usize = 8;

    let size = usize::from(u16::from_le_bytes([*acl.get(2)?, *acl.get(3)?]));
    let count = u16::from_le_bytes([*acl.get(4)?, *acl.get(5)?]);
    if acl.len() < ACL_HEADER || size < ACL_HEADER || size > acl.len() {
        return None;
    }
    let mut rest = &acl[ACL_HEADER..size];
    let mut aces = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let header = rest.get(..ACE_HEADER)?;
        let kind = header[0];
        let flags = header[1];
        let length = usize::from(u16::from_le_bytes([header[2], header[3]]));
        if (kind != ALLOWED && kind != DENIED) || length < ACE_HEADER + SID_HEADER {
            return None;
        }
        let (entry, after) = rest.split_at_checked(length)?;
        let mask = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
        let sid = &entry[ACE_HEADER..];
        let sid_length = SID_HEADER + 4 * usize::from(sid[1]);
        aces.push(Ace {
            kind,
            flags,
            mask,
            sid: sid.get(..sid_length)?.to_vec(),
        });
        rest = after;
    }
    Some(aces)
}

#[cfg(test)]
mod tests {
    use super::{ALLOWED, Ace, DENIED, parse};

    /// A SID of the NT authority with these sub-authorities.
    fn sid(subs: &[u32]) -> Vec<u8> {
        let mut bytes = vec![1, u8::try_from(subs.len()).unwrap(), 0, 0, 0, 0, 0, 5];
        for sub in subs {
            bytes.extend(sub.to_le_bytes());
        }
        bytes
    }

    /// An entry as the system lays it out: header, mask, SID.
    fn entry(kind: u8, flags: u8, mask: u32, sid: &[u8]) -> Vec<u8> {
        let size = u16::try_from(8 + sid.len()).unwrap();
        let mut bytes = vec![kind, flags];
        bytes.extend(size.to_le_bytes());
        bytes.extend(mask.to_le_bytes());
        bytes.extend(sid);
        bytes
    }

    /// An ACL of `count` entries, with `size` in its header, around `entries`.
    fn acl_of(count: u16, size: u16, entries: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = vec![2, 0];
        bytes.extend(size.to_le_bytes());
        bytes.extend(count.to_le_bytes());
        bytes.extend([0, 0]);
        for entry in entries {
            bytes.extend(entry);
        }
        bytes
    }

    /// An ACL whose header agrees with `entries`.
    fn acl(entries: &[Vec<u8>]) -> Vec<u8> {
        let size = 8 + entries.iter().map(Vec::len).sum::<usize>();
        acl_of(
            u16::try_from(entries.len()).unwrap(),
            u16::try_from(size).unwrap(),
            entries,
        )
    }

    /// An entry as `harden_host` sets it: no flags.
    fn ace(kind: u8, mask: u32, sid: &[u8]) -> Ace {
        Ace {
            kind,
            flags: 0,
            mask,
            sid: sid.to_vec(),
        }
    }

    #[test]
    fn pos_the_entries_are_read_in_the_order_they_stand() {
        let user = sid(&[21, 1, 2, 3, 1000]);
        let system = sid(&[18]);
        let bytes = acl(&[
            entry(DENIED, 0, 0x0004_0012, &user),
            entry(ALLOWED, 0, 0x001B_FFED, &user),
            entry(ALLOWED, 0, 0x001F_FFFF, &system),
        ]);

        assert_eq!(
            parse(&bytes),
            Some(vec![
                ace(DENIED, 0x0004_0012, &user),
                ace(ALLOWED, 0x001B_FFED, &user),
                ace(ALLOWED, 0x001F_FFFF, &system),
            ])
        );
    }

    #[test]
    fn pos_the_flags_of_an_entry_are_read_with_it() {
        let user = sid(&[21, 1, 2, 3, 1000]);
        let bytes = acl(&[
            entry(DENIED, 0, 0x12, &user),
            entry(ALLOWED, 0x08, 0x1F, &user),
        ]);

        let aces = parse(&bytes).unwrap();
        assert_eq!(
            aces.iter().map(|ace| ace.flags).collect::<Vec<_>>(),
            [0, 0x08]
        );
    }

    #[test]
    fn neg_an_entry_with_inherit_only_is_another_dacl() {
        // `INHERIT_ONLY_ACE`: the entry does not control access to the object it sits on, so a
        // DACL whose OWNER RIGHTS entry has it gives the owner back `READ_CONTROL | WRITE_DAC`
        // while every entry reads the same as the one `harden_host` sets.
        const INHERIT_ONLY_ACE: u8 = 0x08;
        let user = sid(&[21, 1, 2, 3, 1000]);
        let plain = parse(&acl(&[entry(DENIED, 0, 0x12, &user)])).unwrap();
        let inherit_only = parse(&acl(&[entry(DENIED, INHERIT_ONLY_ACE, 0x12, &user)])).unwrap();

        assert_ne!(plain, inherit_only);
    }

    #[test]
    fn neg_any_flag_of_an_entry_is_another_dacl() {
        // Every bit an entry can carry: the four inheritance bits, `INHERITED_ACE` and the two
        // audit bits. The entries `harden_host` sets carry none (`NO_INHERITANCE`).
        let user = sid(&[21, 1, 2, 3, 1000]);
        let plain = parse(&acl(&[entry(ALLOWED, 0, 0x12, &user)])).unwrap();

        for bit in 0..8 {
            let flags = 1_u8 << bit;
            let flagged = parse(&acl(&[entry(ALLOWED, flags, 0x12, &user)])).unwrap();
            assert_ne!(plain, flagged, "flag {flags:#04x}");
        }
    }

    #[test]
    fn pos_an_acl_with_no_entries_has_none() {
        assert_eq!(parse(&acl(&[])), Some(Vec::new()));
    }

    #[test]
    fn pos_bytes_after_the_last_entry_are_not_read() {
        let user = sid(&[18]);
        let mut bytes = acl(&[entry(ALLOWED, 0, 7, &user)]);
        let size = u16::try_from(bytes.len()).unwrap();
        bytes.extend([0xFF; 12]);

        assert_eq!(parse(&bytes), Some(vec![ace(ALLOWED, 7, &user)]));
        // The header names the size of the ACL, and what lies past it is not the ACL.
        assert_eq!(bytes.get(2..4), Some(&size.to_le_bytes()[..]));
    }

    #[test]
    fn neg_a_buffer_shorter_than_the_header_is_no_acl() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[2, 0, 8, 0, 0, 0, 0]), None);
    }

    #[test]
    fn neg_a_size_past_the_buffer_is_no_acl() {
        let user = sid(&[18]);
        let one = entry(ALLOWED, 0, 7, &user);
        let bytes = acl_of(1, 200, &[one]);

        assert_eq!(parse(&bytes), None);
    }

    #[test]
    fn neg_a_count_past_the_entries_is_no_acl() {
        let user = sid(&[18]);
        let one = entry(ALLOWED, 0, 7, &user);
        let size = u16::try_from(8 + one.len()).unwrap();
        let bytes = acl_of(2, size, &[one]);

        assert_eq!(parse(&bytes), None);
    }

    #[test]
    fn neg_an_entry_that_neither_allows_nor_denies_is_no_acl() {
        let user = sid(&[18]);
        // 2 is a system audit entry and 5 an object entry; neither is one `harden_host` makes.
        for kind in [2, 5, 0x11] {
            let bytes = acl(&[entry(kind, 0, 7, &user)]);
            assert_eq!(parse(&bytes), None, "type {kind}");
        }
    }

    #[test]
    fn neg_an_entry_that_ends_past_the_acl_is_no_acl() {
        let user = sid(&[18]);
        let mut long = entry(ALLOWED, 0, 7, &user);
        // The entry says it is 100 bytes long.
        long[2] = 100;

        assert_eq!(parse(&acl(&[long])), None);
    }

    #[test]
    fn neg_a_sid_that_is_longer_than_its_entry_is_no_acl() {
        // The SID says it has five sub-authorities and the entry has room for one.
        let mut user = sid(&[18]);
        user[1] = 5;

        assert_eq!(parse(&acl(&[entry(ALLOWED, 0, 7, &user)])), None);
    }

    #[test]
    fn neg_an_entry_with_no_room_for_a_sid_is_no_acl() {
        assert_eq!(parse(&acl(&[entry(ALLOWED, 0, 7, &[1, 0, 0])])), None);
    }

    #[test]
    fn neg_another_mask_another_order_or_another_sid_is_another_dacl() {
        let user = sid(&[21, 1, 2, 3, 1000]);
        let system = sid(&[18]);
        let deny = entry(DENIED, 0, 0x12, &user);
        let allow = entry(ALLOWED, 0, 0x1F, &system);
        let base = parse(&acl(&[deny.clone(), allow.clone()])).unwrap();

        let mask = parse(&acl(&[entry(DENIED, 0, 0x13, &user), allow.clone()])).unwrap();
        let order = parse(&acl(&[allow.clone(), deny.clone()])).unwrap();
        let other = parse(&acl(&[entry(DENIED, 0, 0x12, &system), allow])).unwrap();
        let fewer = parse(&acl(&[deny])).unwrap();

        for changed in [mask, order, other, fewer] {
            assert_ne!(base, changed);
        }
    }
}

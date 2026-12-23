//! After `/compact` Claude runs the conversation in a background child, while the session in the
//! pane stays as its host, parked on the child's job (0.x `linkHosts`). The two are one row.

use std::collections::BTreeMap;

use nika_kernel::ids::SessionId;

use crate::features::index::domain::folders::Place;
use crate::features::index::domain::rows::Found;

/// The host of each background child, where exactly one child and one host share a job and both
/// are in one folder group. Two sessions without a folder never share one.
pub(super) fn hosts(
    found: &BTreeMap<SessionId, Found<'_>>,
    places: &dyn Fn(Option<&str>) -> Place,
) -> BTreeMap<SessionId, SessionId> {
    let mut jobs: BTreeMap<&str, Sides<'_>> = BTreeMap::new();
    for (session, one) in found {
        let Some(live) = one.live else { continue };
        if live.background {
            if let Some(job) = &live.job {
                jobs.entry(job).or_default().children.push((session, one));
            }
        } else if let Some(job) = &live.parked_job
            && one.runs()
        {
            jobs.entry(job).or_default().hosts.push((session, one));
        }
    }
    jobs.values()
        .filter_map(|sides| {
            let ([(child, one)], [(host, other)]) = (&sides.children[..], &sides.hosts[..]) else {
                return None;
            };
            // A child the host owns counts, but has an agent of its own and stays a row.
            (one.owned.is_none() && same_folder(one, other, places))
                .then(|| ((*child).clone(), (*host).clone()))
        })
        .collect()
}

/// The sessions of one job.
#[derive(Default)]
struct Sides<'a> {
    children: Vec<(&'a SessionId, &'a Found<'a>)>,
    hosts: Vec<(&'a SessionId, &'a Found<'a>)>,
}

/// Whether the registry folders of both are in one group.
fn same_folder(one: &Found<'_>, other: &Found<'_>, places: &dyn Fn(Option<&str>) -> Place) -> bool {
    let place = |found: &Found<'_>| places(found.live.and_then(|live| live.cwd.as_deref()));
    let (one, other) = (place(one), place(other));
    one.root.is_some() && other.root.is_some() && one.key == other.key
}

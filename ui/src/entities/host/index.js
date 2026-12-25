// What the page can show, judged from the link to the host and the last snapshot it gave.

/** The state of a page over `snapshot` alone: what there is to show of the sessions. */
export function snapshotState(snapshot) {
  if (!snapshot) return 'loading';
  if (!snapshot.sessions_readable) return 'unreadable';
  return snapshot.groups.some((group) => group.kind === 'project') ? 'ready' : 'first-run';
}

/** Whether what `state` holds of the sessions is only what was last known. */
export const lastKnown = ({ link, behind }) => link.state !== 'online' || Boolean(behind);

/** The state of the page that `store` holds. A link that is only connecting is judged by the snapshot it left. */
export function frameState(store) {
  const { link, snapshot } = store.get();
  if (link.state === 'offline' || link.state === 'mismatch') return link.state;
  return snapshotState(snapshot);
}

// The counts of a snapshot. Every place of the page that shows a number takes it from here.
import { stateView } from './state-view.js';

/** The statuses, the highest first. */
const RANK = ['attention', 'failed', 'working', 'waiting', 'ended'];

/** How many sessions of `group` have each status. */
function tally(group) {
  const found = { attention: 0, failed: 0, working: 0, waiting: 0, ended: 0 };
  // An agent that no file of Claude's shows yet runs: it keeps the look of `unseen` and counts as live.
  found.unseen = 0;
  for (const row of group.sessions) {
    const { status } = stateView(row);
    found[status] += 1;
    if (status === 'ended' && row.state === 'unseen') found.unseen += 1;
  }
  return found;
}

/**
 * The counts of `snapshot`, or null without one. Sessions of every group count; `projects` and `workingProjects` count
 * the groups of kind `project`, the second those with a working session. `groups` maps a group's key to its highest
 * `status`, its `live` sessions (attention, working, waiting, not seen yet) and its `needsYou`.
 */
export function counts(snapshot) {
  if (!snapshot) return null;
  const total = { needsYou: 0, working: 0, waiting: 0, projects: 0, workingProjects: 0, groups: new Map() };
  for (const group of snapshot.groups) {
    const found = tally(group);
    total.needsYou += found.attention;
    total.working += found.working;
    total.waiting += found.waiting;
    if (group.kind === 'project') {
      total.projects += 1;
      if (found.working > 0) total.workingProjects += 1;
    }
    total.groups.set(group.key, {
      status: RANK.find((status) => found[status] > 0) ?? 'ended',
      live: found.attention + found.working + found.waiting + found.unseen,
      needsYou: found.attention,
    });
  }
  return total;
}

/** The words of a count badge: none for 0, "99+" above 99. */
export function badge(n) {
  if (n <= 0) return '';
  return n > 99 ? '99+' : String(n);
}

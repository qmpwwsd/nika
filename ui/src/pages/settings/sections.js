// The sections of Settings: their line, the settings each of them holds and what draws them. Their names and icons are
// the entity's. A section's `render({ draft, store, bridge, theme, readShell })` gives `{ el, rows }`.
import { SETTINGS_PAGES } from '../../entities/site/index.js';
import { about } from './about.js';
import { agents } from './agents.js';
import { compact } from './compact.js';
import { general } from './general.js';
import { integrations } from './integrations.js';
import { models } from './models.js';
import { notifications } from './notifications.js';
import { permissions } from './permissions.js';
import { terminal } from './terminal.js';

const RENDERS = { general, models, permissions, agents, compact, notifications, integrations, terminal, about };

// The line under the title of each section, and its paths.
const DETAILS = {
  general: [
    'Appearance, page width and startup',
    ['ui.theme', 'ui.pageWidth', 'ui.density', 'ui.singleKeyShortcuts', 'host.afterRestart'],
  ],
  models: [
    'Which model each role starts with',
    ['models.orchestrator', 'models.reasoner', 'models.builder', 'models.scout'],
  ],
  permissions: ['How new agents start', ['permissionMode']],
  agents: ['Limits and the session view', ['limits.maxAgents', 'ui.sessionView']],
  compact: ['When a long session is summed up', ['compaction.enabled', 'compaction.pct', 'compaction.window']],
  notifications: ['Desktop alerts', ['notifications.needsYou', 'notifications.workflowFailed']],
  integrations: [
    'Remote Control and attachments',
    ['remoteControl.enabled', 'remoteControl.prefix', 'attachments.keepDays'],
  ],
  terminal: ['The terminal in a session', ['terminal.engine', 'terminal.theme']],
  about: ['', []],
};

export const SECTIONS = Object.freeze(
  SETTINGS_PAGES.map((section) => {
    const [sub, paths] = DETAILS[section.id];
    const { render } = RENDERS[section.id];
    return Object.freeze({ ...section, sub, paths: Object.freeze(paths), render });
  }),
);

/** The id of the first of `sections` that holds `path`, or null. */
export const pageOf = (path, sections = SECTIONS) =>
  sections.find((section) => section.paths.includes(path))?.id ?? null;

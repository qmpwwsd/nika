// Models & effort: one row for each role over the host's list of models, with a text field for a custom id.
import { field, h, select } from '../../shared/index.js';
import { followRow, optionKeeper, row } from '../../widgets/settings-rows/index.js';

const ROLES = [
  ['orchestrator', 'Orchestrator', 'Splits work and decides'],
  ['reasoner', 'Reasoner', 'Design, planning and analysis'],
  ['builder', 'Builder', 'Implementation and tests'],
  ['scout', 'Scout', 'Finds files and facts'],
];
/** The groups of the list, in the order in which they are shown. */
const GROUPS = { latest: 'Latest', alias: 'Aliases', older: 'Older' };
// A colon is in no model id that the field takes.
const CUSTOM = ':custom';
const CUSTOM_ID = /^[a-zA-Z0-9][a-zA-Z0-9._[\]-]{0,63}$/;
const CUSTOM_PROBLEM = 'Letters, digits and . _ - [ ] only, 64 at most.';
const UNREAD = 'The list of models could not be read.';

/** A context size as "1M" or "200K", or null. */
function sizeOf(window) {
  if (!Number.isFinite(window) || window <= 0) return null;
  return window >= 1_000_000 ? `${window / 1_000_000}M` : `${Math.round(window / 1000)}K`;
}

const rankOf = ({ group }) => {
  const at = Object.keys(GROUPS).indexOf(group);
  return at < 0 ? Object.keys(GROUPS).length : at;
};

function optionOf({ id, label, group, window }) {
  const size = sizeOf(window);
  const name = typeof label === 'string' && label ? label : id;
  return {
    value: id,
    label: size ? `${name} · ${size}` : name,
    group: Object.hasOwn(GROUPS, group) ? GROUPS[group] : undefined,
  };
}

/** The options over `list`, which is null before it is read; `ids` that it does not hold come first. */
function optionsOf(list, ids) {
  const models = list ?? [];
  const lacking = [...new Set(ids)].filter((id) => typeof id === 'string' && !models.some((one) => one.id === id));
  return [
    ...lacking.map((id) => ({ value: id, label: list ? `${id} (not in the list)` : id })),
    ...[...models].sort((a, b) => rankOf(a) - rankOf(b)).map(optionOf),
    { value: CUSTOM, label: 'Custom' },
  ];
}

/** The text field of a custom id, named for the screen reader only: the row already shows the role. */
function customField(title, onInput) {
  // No maxlength: a browser would cut a pasted id without a word, and the cut one could pass the check.
  const made = field({ label: `${title} custom model id`, onInput });
  made.el.querySelector('label').className = 'field-label visually-hidden';
  return made;
}

/** The select of one role and, while Custom is chosen, its text field. */
function modelControl({ title, path, role, draft, store }) {
  const saved = () => store.get().settings?.models?.[role];
  const listed = (id) => (store.get().models ?? []).some((one) => one.id === id);
  const edited = () => draft.changed().includes(path);
  // An edit that the list does not hold can only have come from the field.
  let open = edited() && !listed(draft.get(path));
  let wasEdited = edited();
  let writing = false;

  const pick = select({ label: title, options: optionsOf(null, []), value: null, onChange: chosen });
  const keep = optionKeeper(pick);
  const text = customField(title, typed);
  const el = h('div', { class: 'set-model' }, pick.el, open && text.el);

  function write(value, problem) {
    writing = true;
    draft.set(path, value, problem);
    writing = false;
  }

  function typed(value) {
    write(value, CUSTOM_ID.test(value) ? null : CUSTOM_PROBLEM);
  }

  function setOpen(on) {
    open = on;
    if (on) el.append(text.el);
    else text.el.remove();
  }

  function chosen(value) {
    if (value !== CUSTOM) {
      setOpen(false);
      write(value, null);
      return;
    }
    setOpen(true);
    text.set(draft.get(path) ?? '');
    text.target.focus();
  }

  function set(value) {
    // Discard, a save and settings from elsewhere end an edit; typing the saved id back does not close the field.
    if (wasEdited && !edited() && !writing) setOpen(false);
    wasEdited = edited();
    keep(optionsOf(store.get().models, open ? [saved()] : [saved(), value]));
    pick.set(open ? CUSTOM : value);
    if (open) text.set(value ?? '');
  }

  const setOff = (why) => {
    pick.setOff(why);
    text.setOff(why);
  };
  return { el, target: pick.target, set, setOff, input: () => (open ? text.target : null) };
}

function modelRow([role, title, hint], { draft, store }) {
  const path = `models.${role}`;
  const control = modelControl({ title, path, role, draft, store });
  const unread = () => store.get().models === null && 'models.list' in store.get().failed;
  const made = row({ title, path, draft, control, hint: () => (unread() ? `${hint}. ${UNREAD}` : hint) });
  return followRow(made, store, (state) => [state.models, state.failed, state.settings?.models?.[role]]);
}

function render(ctx) {
  const effort = row({ title: 'Effort', hint: "nika has no effort setting yet. Claude's own default is used." });
  const rows = [...ROLES.map((role) => modelRow(role, ctx)), effort];
  const el = h(
    'div',
    { class: 'set-rows' },
    rows.map((one) => one.el),
  );
  return { el, rows };
}

export const models = Object.freeze({ render });

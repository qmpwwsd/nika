// Page side of the shared save flow (SF, src/project-save.js): the unified-diff view every save preview uses, and the sentences for a
// refused or conflicting save. Every server string goes through h() (textContent); nothing here builds markup.
import { h } from './dom.js';
import { errText } from './ui.js';

/** A unified diff (src/diff.js) as a focusable <pre>: one row per line with the old and new line numbers and a +/- mark; at most 1500 rows. */
export function diffEl(text) {
  const pre = h('pre', { class: 'diff', tabindex: '0', 'aria-label': 'Changes' });
  const lines = text.split('\n');
  let o = 0;
  let n = 0;
  let inHunk = false;
  const cap = 1500;
  for (const [i, line] of lines.entries()) {
    if (i >= cap) {
      pre.append(h('span', { class: 'dl d-note' }, `\u2026 ${lines.length - cap} more lines are not shown.`));
      break;
    }
    if (line === '' || (!inHunk && (line.startsWith('--- ') || line.startsWith('+++ ')))) continue;
    if (line.startsWith('@@')) {
      inHunk = true;
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
      if (m) {
        o = Number(m[1]);
        n = Number(m[2]);
      }
      pre.append(h('span', { class: 'dl d-hunk' }, h('span', { class: 'dn' }), h('span', { class: 'dn' }), h('span', { class: 'dm' }), h('span', { text: line })));
      continue;
    }
    if (line.startsWith('\\')) {
      pre.append(h('span', { class: 'dl d-hunk' }, h('span', { class: 'dn' }), h('span', { class: 'dn' }), h('span', { class: 'dm' }), h('span', { text: line })));
      continue;
    }
    const k = line[0];
    pre.append(h('span', { class: `dl ${k === '+' ? 'd-add' : k === '-' ? 'd-del' : 'd-ctx'}` },
      h('span', { class: 'dn', text: k === '+' ? '' : String(o) }),
      h('span', { class: 'dn', text: k === '-' ? '' : String(n) }),
      h('span', { class: 'dm', text: k === '+' ? '+' : k === '-' ? '\u2212' : '' }),
      h('span', { text: line.slice(1) || ' ' })));
    if (k !== '+') o += 1;
    if (k !== '-') n += 1;
  }
  return pre;
}

// Constant sentences by the `code` of an answer (docs/contracts/api-app.md): the page never shows a server text for these.
const BY_CODE = {
  EHASH: 'The file changed on disk. Nothing was written.',
  ENOENT: 'The file is gone from disk.',
  ESYMLINK: 'A folder or file is a symbolic link; nika never follows links.',
  ENOTREG: 'Not a regular file.',
  EOWNER: 'Owned by another user.',
  ENLINK: 'The file has more than one hard link.',
  EMODE: 'The folder can be changed by other users (group or world write).',
  EFBIG: "Larger than nika's limit.",
  ENOTDIR: 'A part of the path is not a folder.',
  ETEXT: 'Holds characters nika does not save.',
  ECONTROL: 'Holds characters nika does not save.',
  EENCODING: 'Not valid UTF-8 text.',
  EEOL: 'Mixed line endings.',
};

/**
 * The sentence for a failed save answer `r` ({ status, body: { error, code } }): a constant by `error` and `code`, else the server's
 * own short message (errText). A 409 `conflict` without a code means a file changed while the save ran.
 */
export function saveErrorText(r) {
  const { error, code } = r?.body ?? {};
  if (code === 'EEXIST') {
    if (error === 'conflict') return 'A file with that name exists.';
    if (error === 'refused') return 'Too many saves in the same second. Try again.';
  }
  if (error === 'conflict' && !code) return 'Files changed while saving. Nothing more was written.';
  if (typeof code === 'string' && Object.prototype.hasOwnProperty.call(BY_CODE, code)) return BY_CODE[code];
  return errText(r);
}

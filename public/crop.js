// Cutting Claude's dialog out of the terminal view (nika 0.5.1 item E; design DES-A sections 1.5 and 3, docs/design/spec.md 9.19).
// While nika shows its own panel for what Claude asks (the permission prompt, a question, a review, a plan approval, the feedback survey), the
// mirror ends above Claude's version of it and a strip names what to answer below. This file holds the pure rules: which panel is up
// (panelOf), and the row where the mirror ends for it (cropOf). It has no DOM and makes no request; session.js hands it the cleaned values and the
// capture, and Node tests every rule (test/crop.test.js). Row numbers are the server's display-only `top` fields; they are never part of a sig,
// an identity or a guard, and a missing, odd or out-of-range one only means "no crop" (the whole screen shows, as before).
// Keep this file ASCII: write every symbol as an escape.

import { inked } from './fit-ui.js'; // a leaf too (no imports), so no cycle

/** The strip's text while only the input box is cut (the message box below mirrors it). */
export const INPUT_TEXT = 'Input box \u00b7 mirrored in the message box below';

/** The strip's text for each panel kind (never colour alone: the strip has its own icon and these words). */
export const CROP_TEXT = Object.freeze({
  question: "Claude's question \u00b7 answer it in the form below",
  review: 'Your answers \u00b7 submit them in the form below',
  plan: 'Plan approval \u00b7 the plan is above, answer in the form below',
  model: 'Switch model? \u00b7 answer it in the form below', // R8 (0.6.0): the plan dialog's variant that confirms a model switch
  prompt: 'Permission prompt \u00b7 answer it in the panel below',
  survey: 'Feedback question \u00b7 answer it in the panel below',
});

const FORM_KINDS = new Set(['question', 'review', 'plan', 'model']);

/**
 * R8 (0.6.0): the dialog kind a panel kind reads from the capture. The Switch-model confirmation is a plan dialog (`at: 'plan'`) that carries a `title`, so its panel
 * kind is `model` (its own strip words, never "Plan approval"); every other kind reads the dialog whose `at` is its own name.
 */
const dialogAt = (kind) => (kind === 'model' ? 'plan' : kind);

/** R8: a plan dialog with a title (a non-empty text) is the Switch-model variant; anything else is a plain plan. */
const isModel = (d) => d?.at === 'plan' && typeof d.title === 'string' && d.title !== '';

/**
 * R1 (0.5.2, design 051c section 1): the crops whose panel holds everything the user needs (the question, the review, the feedback survey). Their crop may
 * start at row 0, so the strip alone shows, and it leaves out the blank rows right above it. A permission prompt's command and a plan's text are only in the
 * mirror: their crop starts at row 1 or lower and is never trimmed.
 */
const ROOM_KINDS = new Set(['question', 'review', 'survey']);

/** R1: the crop line moved up past the blank rows right above it, never below row 0, so the strip sits under the last row with ink. Rows that are not a list leave `top` alone. */
export function trimTop(rows, top) {
  if (!Array.isArray(rows)) return top;
  let t = top;
  while (t > 0 && !inked(rows[t - 1])) t -= 1;
  return t;
}

/**
 * The lengths src/mode.js cuts a permission prompt's text at: an option label at 80 characters (`clean(p.join(' '), 80)`) and the question at 200
 * (`clean(question, 200)`). clean() in src/text.js slices and appends nothing, so a cut text looks like any other: it is only known by being exactly
 * that long. A test (test/crop.test.js) reads src/mode.js and fails when these two numbers stop matching it.
 */
export const PROMPT_LABEL_CUT = 80;
export const PROMPT_QUESTION_CUT = 200;

/**
 * R2 (0.5.2, design 051c 2.2): the terminal column's layout: 'crop' while a question, review or survey crop is drawn under a shown panel, 'panel' while any other
 * panel or the attention note is shown, null otherwise or before the Fit has a frame measured with no panel up (`measured` false: the box keeps the flex layout and
 * the Fit measures as before). Only the value true counts for `measured` and `panelShown`; `crop` is cropOf's answer.
 */
export function layoutOf(v) {
  if (v?.measured !== true || v.panelShown !== true) return null;
  const crop = v.crop;
  return crop !== null && typeof crop === 'object' && ROOM_KINDS.has(crop.kind) ? 'crop' : 'panel';
}

/**
 * Which of nika's own panels is up, or null. `v` is { promptShown, prompt, formShown, formLive, dialog, surveyShown, survey }: what the page has
 * drawn (the *Shown and formLive flags) and the cleaned values it drew from. Checked in this order, and a flag counts only when it is `true`:
 *   1. the permission-prompt panel                      -> { kind: 'prompt', bypass }, bypass when any option is marked bypass (cleanPrompt marks
 *      every option when the window mentions it); a prompt with no options list is taken as bypass, never as safe;
 *   2. the dialog form, live (not terminal mode), with a ready dialog of kind question, review or plan -> { kind, bypass: dialog.bypass === true }
 *      (R8: a plan dialog with a title, the Switch-model confirmation, is kind 'model');
 *   3. the survey panel with a ready (answerable) survey -> { kind: 'survey', bypass: false }.
 * Everything else (an unreadable dialog, the form still reading, a terminal-only survey, a hidden panel) is null: nika's panel cannot answer there.
 */
export function panelOf(v) {
  if (v?.promptShown === true && v.prompt) {
    const options = v.prompt.options;
    return { kind: 'prompt', bypass: !Array.isArray(options) || options.some((o) => o?.bypass === true) };
  }
  if (v?.formShown === true && v.formLive === true && v.dialog?.state === 'ready' && FORM_KINDS.has(v.dialog.at)) {
    return { kind: isModel(v.dialog) ? 'model' : v.dialog.at, bypass: v.dialog.bypass === true };
  }
  if (v?.surveyShown === true && v.survey?.state === 'ready') return { kind: 'survey', bypass: false };
  return null;
}

/**
 * True when a permission prompt's text may have been cut by the server, or cannot be measured: the question or any option label is as long as the
 * cut (PROMPT_*_CUT), or the options are not a list, or a label or the question is not text. A null question is not a cut one (nothing was cut from
 * nothing). The crop would hide the tail of what the user approves (the scope of an "always allow" option), so such a prompt is never cropped.
 */
function promptCut(p) {
  if (p === null || typeof p !== 'object' || !Array.isArray(p.options)) return true;
  if (p.question !== null && p.question !== undefined && (typeof p.question !== 'string' || p.question.length >= PROMPT_QUESTION_CUT)) return true;
  return p.options.some((o) => typeof o?.label !== 'string' || o.label.length >= PROMPT_LABEL_CUT);
}

/**
 * Where the mirror ends for `panel` (panelOf's answer), as { top, kind }, or null for no crop. `body` is the capture body (rows, prompt, dialog,
 * survey); `passOn` is Type into pane (on shows the whole screen) and `dialogSig` the sig of the dialog the form was drawn for.
 * No crop when: there is no panel, or it carries bypass, or Type into pane is on; the capture's own bypass flag is set (the prompt's, the dialog's);
 * the dialog is not ready, is not of the panel's kind, or its sig is not the form's (a dialog read for another screen); the survey is not ready;
 * the prompt's question or an option label is as long as the server's cut (promptCut: the tail of what the user approves would be hidden);
 * or the source's `top` is not a whole number from 0 (a question, review or survey; 1 for a prompt or plan) to the last row. For the first three the blank
 * rows right above `top` are left out of the view (trimTop), so the answer's `top` can be lower than the source's.
 */
export function cropOf(body, panel, { passOn = false, dialogSig = null } = {}) {
  if (!panel || panel.bypass === true || passOn) return null;
  const kind = panel.kind;
  let source = null;
  if (kind === 'prompt') {
    if (body?.prompt?.bypass !== true && !promptCut(body?.prompt)) source = body?.prompt;
  } else if (FORM_KINDS.has(kind)) {
    const d = body?.dialog;
    if (d?.state === 'ready' && d.at === dialogAt(kind) && isModel(d) === (kind === 'model') && d.bypass !== true && typeof d.sig === 'string' && d.sig !== '' && d.sig === dialogSig) source = d;
  } else if (kind === 'survey') {
    if (body?.survey?.state === 'ready') source = body.survey;
  }
  const top = source?.top;
  const n = Array.isArray(body?.rows) ? body.rows.length : 0;
  const room = ROOM_KINDS.has(kind);
  if (!Number.isInteger(top) || top < (room ? 0 : 1) || top >= n) return null;
  return { top: room ? trimTop(body.rows, top) : top, kind };
}

# ADR 0024 — The host owns each terminal and models its screen

Date 2026-12-25 · Status accepted (nika 1.0, epic E4) · Spec
`docs/superpowers/specs/2026-12-12-nika-1.0-design.md`, sections 3.3, 3.5, 3.8 and 4.3 S9, S14 · Threat rows:
`docs/security-1.0.md`.

This ADR describes the 1.0 host as built at the end of epic E4. It replaces ADR 0005 and ADR 0007 in 1.0.

## Context

0.x puts agents into tmux panes, reads them with `capture-pane` and types into them with `send-keys`. 1.0 runs on
macOS, Linux and Windows without tmux. The host (ADR 0023) starts each agent itself, so it needs to own the terminal the
agent runs in, know what that terminal shows, and let a person watch it and type into it.

## Decision

### One terminal and one screen per agent, in the host

The host opens one PTY for each agent (ConPTY on Windows) and keeps one `vt100` screen for it, with no scrollback. The
program's output goes into a bounded queue (256 KiB). One thread per terminal feeds the screen from that queue. Typed
input goes into a second bounded queue (256 KiB), and one thread per terminal writes it to the program.

What the host knows about the screen (rows, footer, dialogs) comes from this model only.

### One output filter, two profiles

Every byte that leaves the host for a viewer passes one filter that keeps a fixed list of sequences and drops the rest.
The `attach` profile is for a user's own terminal. The `app` profile is the same without the mouse modes and focus
reporting, for the app's terminal view. Window titles, clipboard writes, hyperlinks and every other string sequence are dropped.

The host answers no terminal query. A query in the output reaches no viewer and gets no reply.

### A new viewer gets a repaint, not a replay

A viewer that joins, or that fell behind, gets bytes that draw the current screen from the model: a reset of the modes,
the screen, and the modes the program has set, through the viewer's filter profile. It then gets the output that follows.
Each viewer has its own queue (256 KiB). A queue that would pass its limit is emptied and the viewer gets a new repaint,
so it never gets half a sequence.

A repaint of a program on the alternate screen does not draw the primary screen under it.

### The stream takes over its connection

`session.view` and `session.attach` answer once, and the connection then carries only frames of this one view: repaint,
output and end from the host; input, size and detach from the client. Input frames are accepted on an attach only.
`session.attach` is for the CLI user only, and the host checks that the caller is still alive when it attaches.

### The newest claim sets the size

Opening a view, a resize and typed input are claims on the size. The newest claim that is still there wins. All app
views share one claim. A terminal changes size at most once per 50 ms, and only the newest claim waiting is applied.

### A screen that fails fails alone

Every call into the screen model is guarded. A panic in it, or a call that someone finds running for longer than 2 s,
makes this one agent's screen unavailable for good. The program and every other terminal go on.

## Numbers that hold now

| Number | What it bounds |
|---|---|
| 30 ms | Output counts as at rest after this long without a byte |
| 300 ms | The longest a reading of the screen waits for rest |
| 2 s | The hang limit of the screen model, and how long a full queue may have no room |
| 30 s | The limit on one write to a stream's client |
| 256 KiB | Each of the parse queue, the input queue and each viewer's queue |
| 8 | Viewers of one terminal |
| 16 | Stream connections of the host |

## Looked at and left

| Option | Why left |
|---|---|
| tmux, as in 0.x | Not there on Windows, a second program to install, and state that lives outside the host |
| A `screen` event with rows | A viewer gets the terminal's own stream instead; no one needs a second form of the screen |
| A ring of raw output, replayed on join | A replay can start inside a sequence and repeats what was already answered or cleared |
| libghostty-vt as the screen model (+G) | Needs a Zig toolchain and community bindings; switch only if `vt100` shows problems |

## Panics caught

The hostile output corpus (12 named entries and 500 generated streams) caught no panic, in `vt100` or in nika, and
nothing hung. It found two limits of the model: a narrow character made wide in the bottom-right cell cannot be drawn
again (RES-E4-2), and 256 KiB of scroll sequences takes more than 2 s in a release build. The host feeds the model
16 KiB at a time, so one call stays near 0.2 s.

## Residuals

| Id | Limit |
|---|---|
| RES-E4-1 | The bypass check does not fold look-alike letters of other alphabets into Latin letters, as in 0.x |
| RES-E4-2 | A repaint does not restore a scroll region |
| RES-E4-2 | A repaint does not restore the line-drawing character set |
| RES-E4-2 | A repaint does not restore a saved cursor position |
| RES-E4-2 | A repaint can differ in the bottom-right cell: two cases, one also with a character made wide by U+FE0F |
| RES-E4-2 | U+FFFD is counted as one cell wide, but the model drops it |
| RES-E4-2 | Input already written stays with the program after the input queue answers that it is full |
| RES-E4-3 | A signal that ends the CLI during an attach leaves the user's terminal raw; `reset` repairs it |
| RES-E4-3 | On Windows, Ctrl-Break does the same |
| RES-E4-3 | On Windows, from a rare start state, quick edit can stay on, hidden, and take the mouse |
| RES-E4-4 | A call that hangs in the screen model keeps its thread for ever |
| RES-E4-4 | When that call is a viewer's own, it also keeps the connection's thread, a viewer place and a stream place |
| RES-E4-4 | A reading of the screen's facts, or a resize that is due, can keep one caller's thread the same way |

Other limits of this design:

- A size claim waits behind a resize call to the terminal that hangs.
- The host checks who attaches when the attach starts, not again while it runs.
- When the program ends and a client reads nothing, the end of its stream can take up to 30 s.
- `Ctrl-]` takes effect only once the user's own terminal takes output again.
- Bytes accepted before an attach ended can still be typed into the agent.
- A terminal smaller than the agent's screen shows wrapped rows until someone types in it. The "terminal attached" count
  follows an attach or detach within about 1 s.
- An attach in the first moment of an agent, before its program has switched to the alternate screen, clears the visible
  page of the user's terminal: the repaint of the main screen is drawn over it (D-48).
- On Windows, ConPTY keeps mouse mode 1003 for itself (seen in CI), so the host and its viewers never get it.
- `vt100` ignores some sequences that the filter keeps (`ESC D`, `ESC E`, the line-drawing character set, and some
  cursor sequences), so a viewer can show another picture than the model. Whether to drop them is an open question for
  the owner, to be answered before the first guard of epic E5 reads the model.

## Live checks

All with a real Claude Code. LC-1 to LC-3 ran in a throwaway folder; LC-4 and LC-5 ran with the repository folder as the
project and a host of their own.

- **LC-1** (2.1.357, private tmux): the trust dialog's footer is in lower case and wraps under 34 columns, and a typed
  letter changes nothing. The import dialog did not show in two starts.
- **LC-2** (2.1.358, the host's own PTY): one turn, the model picker, two resizes and `/exit`. No finding. The rows of
  the model matched tmux at six points, and each repaint matched the original. Inline mode and a long turn with tools
  were not covered.
- **LC-3** (2.1.358, plan mode): 268 captures at three sizes were all taken at rest, none inside a synchronized update,
  and each repaint was equal. 30 ms and 300 ms stay the defaults.
- **LC-4** (2.1.358, macOS, `nika attach`): the real screen showed, typing and a resize worked, `Ctrl-]` gave the
  terminal back, a second attach showed the same picture with the unsent text, and `/exit` ended the agent and the
  attach. The log held no typed text. It found that after `/exit` the closing line stood over what Claude had printed:
  the CLI left the alternate screen a second time, which moves the cursor to the saved place. The restore now keeps the
  cursor on the main screen. Seen again after the fix: after `Ctrl-]` and after `/exit` every line of the page and of
  Claude stood in its place, with the closing line below. Linux and Windows have the CI demo only.
- **LC-5** (2.1.358, macOS, two attaches): the size followed the terminal that was typed in last, both ways, and the count
  went 2, 1, 0.

## Consequences

- nika 1.0 needs no tmux.
- A person can watch and type into any agent from a terminal or from the app.
- What nika knows about a screen is as good as `vt100`'s model of it.
- An ended host ends its agents' terminals.

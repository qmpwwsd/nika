# ADR 0026 — The app's shell and its bridge to the host

Date 2026-12-25 · Status accepted (owner approved the 1.0 design on 2026-12-12) · Spec
`docs/superpowers/specs/2026-12-12-nika-1.0-design.md` (4.1, 4.3 S17, S18) · Host and channel: ADR 0023 · Threat rows:
`docs/security-1.0.md`.

This ADR describes `nika-app` as built in epic E7. Linux and Windows are checked only by CI.

## Context

- The window shows bundled pages. What a page script may do is what the shell's commands let it do.
- The host takes app-only operations from a verified app (CH-10), so whatever the shell forwards has the app's rights.
  The host cannot tell a click of the user from an injected script.
- The host is a separate process that may be off, starting, gone, or of another protocol major.

## Decisions of the window (D1 to D10)

- **D1 Page root.** `ui/index.html` moved to `ui/src/index.html`; `frontendDist` is `../../ui/src`. Tauri embeds every
  file of that folder, so tests (`ui/test`) and fakes (`ui/dev`) stay outside it.
- **D2 Identity until E11.** Bundle id `io.github.qmpwwsd.nika.next`; the fakes build uses
  `io.github.qmpwwsd.nika.fakes`. Tauri derives the single-instance name and the webview data folder from the id, so
  the 1.0 window never meets the installed 0.6 app (`io.github.qmpwwsd.nika`). E11 takes the final id.
- **D3 Fakes window.** The feature `test-fakes` swaps the embedded assets for the files of `ui/dev` and `ui/src`, uses
  its own id and an incognito webview, and has no code path to a host and no dialog. It does not compile without
  `debug_assertions`.
- **D4 Release proof.** "Release" means built without `test-fakes`. `tests/release.rs` checks that the embedded files
  equal `ui/src` and that none names the fake.
- **D5 Button fill.** White on the spec's accent `#4F7BFF` is 3.74:1, below 4.5:1. The accent keeps its value for marks
  and lines; filled buttons use `--accent-fill` (`#3F68EC` dark).
- **D6 Control border.** The prototype's input border `#2A2E37` is below 3:1. Inputs and switches use
  `--border-control`.
- **D7 No `'wasm-unsafe-eval'` yet.** The terminal widget needs it; E8 adds both together.
- **D8 Tauri features.** `default-features = false` with `wry`, `compression`, `common-controls-v6`, `x11`,
  `tray-icon`, `image-png`. So no `dynamic-acl` and no `devtools`.
- **D9 Icons.** The set is drawn for nika on a 24 grid. Only the icons E7 uses, plus the 16 kind icons of `KindIcon`,
  are in it.
- **D10 Needs you.** Until E5 brings card events, "needs you" is read from the `agents` snapshot
  (`state: "attention"`).

## The link to the host

- **Two connections.** One carries calls, one the subscription and its events. After an attach or a view a connection
  carries stream frames only, so the page may not ask for one.
- **States.** `connecting`, `online`, `offline` with a reason, and `mismatch` for a host of another major.
- **Times, in this order.** A call waits at most 9 s for its connection, 10 s to write its request (in all, however
  slowly the host takes the bytes) and 10 s for the answer; the page waits 30 s. A compile-time assert keeps the first
  three below the last, so a request that is still sent is answered before the page gives up.
- **One slow answer ends the link.** An answer later than 10 s breaks the call connection, which all calls share, so
  both connections are dropped and made again. E5, E6 and E8 have to answer at once and report by event.

## What the page may ask

- **Commands.** `host_call`, `pick_folder`, `open_link`, `window` and `theme`, for window `main` on the app's own
  origin. The only plugin permissions are `core:event` listen and unlisten.
- **`page_may`.** Every operation of `nika-kernel` has a row, one `match` arm each and no `_`, so a new operation does
  not compile until someone decides. Never: `hello`, `hook.deliver`, `shutdown` (`shell`); `projects.add` (`picker`);
  `session.view`, `session.attach`, `session.resize` (`stream`). All others: ask. E5 and E6 add `session.new` with a
  folder and attachment operations with bytes: never, reason `picker`.
- **Before a thread is started** an unknown name is `unsupported`, args that are no object are `invalid`, and a request
  over the frame limit of 1 MiB is `invalid`.
- **At most 16 calls in flight.** One more is `unavailable`, reason `busy`. A call the page stopped waiting for keeps
  its place until its thread ends.
- **`pick_folder`** takes no argument. While the link is not online it answers as a call would and opens nothing. It
  opens one dialog at a time (a second is `conflict`, reason `dialog-open`; a picked folder that is gone is
  `not_found`), takes only an absolute path that is a folder after its links are
  resolved and that is UTF-8, and sends `projects.add` itself. The page gets the host's answer, which names the folder;
  nothing is logged. A closed dialog answers null.
- **The dialog** is `tauri-plugin-dialog` 2.8.4, called from Rust only; the capability grants the page none of its
  commands. The plugin's script replaces `alert` and `confirm` in the page with calls that are refused; nika's pages
  use neither.
- **Threads.** The command is asynchronous and waits for the dialog on a thread of its own, holding no lock and no call
  slot, so the window does not freeze. The plugin starts the dialog from the main thread without blocking it: a sheet
  on macOS, the GTK thread's idle callback on Linux, and a thread of its own on Windows (`rfd` 0.17.2, read, not run).

## The desktop: tray, quit, login entry, notifications

- **Tray.** A status line, up to 8 projects, Open nika, Start at login, Quit nika, and Quit and end all agents. Its
  data is the events the page gets, and a `snapshot.get` of its own while it has none. A project opens the window on
  that project. With a tray, closing the window hides it; where no tray can be made, closing it quits the app. On macOS
  the Quit of the menu bar is the tray's Quit nika.
- **Quit nika** ends the app only. The host and its agents go on.
- **Quit and end all agents** asks in a native dialog that names up to ten agents and counts the rest. After the yes it
  reads the agents again and asks again when one is new, then sends `shutdown { end_agents: true }`. With no agent
  working or waiting it quits without a question and sends no `shutdown`. When a call fails, the app quits only if the
  host is seen gone within 2 s; else it says that the agents could not be ended and stays open.
- **Restart the host** is offered for a host of another major. The question gives the number of agents, from a greeting
  made right before it. After the yes the app greets again and asks again when there are more. Then it ends the old
  host and its agents and starts the new one.
- **Questions.** The safe button is the default, only the button with the action's own name is a yes, and one question
  is open at a time (a second is `conflict`, reason `question-open`). On Linux the dialog reads its message as a
  format, so every `%` is doubled. The page cannot answer or skip a question, and it may not send `shutdown`.
- **Start at login.** `tauri-plugin-autostart` 2.7.0, called from Rust only. The entry is named `nika-next` and starts
  the app with `--hidden`, which keeps the window hidden when there is a tray. The library writes it, not `private_fs`:
  a Launch Agent on macOS, an XDG autostart file on Linux, a `Run` registry value on Windows. On Windows the library
  tries the machine-wide key first and takes the user's only when that is refused, so an elevated app writes the entry
  for all users (read in `auto-launch` 0.6.0, not run). The tray and the page can both switch it, without a question.
  It is switched on only when the program's path holds letters, digits and `/ \ : . _ - +` alone, because the library
  writes the path without quoting it.
- **Notifications.** `tauri-plugin-notification` 2.8.1, called from Rust only; the page gets none of its script or
  commands. One is shown for a session that needs the user and did not in the last snapshot; more than three at once
  are one with the count. None for the first snapshot, while the window has the focus, or before a settings answer has
  said that `notifications.needsYou` is on. The title is `nika` and the body a fixed text with the project's and the
  agent's name, cleaned, cut to 40 characters and escaped on Linux. A session's name and the host's words for the need
  are never in one.
- **Migration notice.** The shell adds nothing of its own. The page shows the `notices` of `settings.get` in a banner,
  and its OK button sends `notices.seen`; if that is refused, the banner stays.

## Residuals

- **An agent can end unnamed.** One that starts after the last reading and before the host takes `shutdown` is ended
  by Quit and end all agents without having been named.
- **The restart question has a count and no names.** An agent that starts after the last greeting is ended without
  having been counted, and one that takes the place of another is not seen.
- **Start at login is refused for some paths** (a space or a special character) until E11 quotes the path. On Linux a
  `\` is still taken, though a desktop entry reads it as an escape; E11 refuses it there.
- **One instance, macOS.** The plugin listens on a socket in `/tmp` named after the bundle id, and a second start sends
  its arguments and folder there. Before nika registers the plugin it looks at that path, without following a link:
  only nothing, or a socket of the user's own, lets it register. Anything else, a second macOS user's running nika
  included, leaves the app without the lock, unlogged: two windows can open, and nothing is sent. What stays open:
  someone who swaps the path between the look and the plugin's connect still receives the arguments and folder, and
  that start ends without a window. The first app reads one connection at a time with no size limit or timeout, so one
  open connection (same user or root, with the usual umask) blocks every later second start, which still exits 0, and
  a large write grows its memory. Two starts at the same moment can both take the lock. nika ignores the arguments and
  folder it receives.
- **One instance, Linux.** A session bus name. A process of the same user can take it first or call its method; a hung
  first app can leave a second start waiting with no window; without a bus there is no lock.
- **One instance, Windows.** A mutex per logon session. A process in the session can create it first, so the app exits
  with no window, or send the first app a message.
- **Module paths.** `GTK_*`, `GIO_*` and `GDK_PIXBUF_*` are not refused, because desktops and AppImage launchers set
  them. E11 looks again.
- **`open_link`.** It has no rate limit.
- **A silent refusal.** An app that refuses its environment says why on its error output only, so a start from the Dock
  or a menu shows nothing. E11 may add a native message.
- **macOS and a shutdown.** macOS can lose the wakeup of a read whose socket another thread shuts down. Solved in E7.3:
  on Unix a waiting read also watches a wake pair that the clones of a connection share.

## What E11 finishes of S17

- The app's installed place on each system, so that the host's app check accepts the real layout.
- "Genuine app" by an embedded hash is proposed, not decided (spec 4.3 S17); today it is the path.
- "Restart the host" after an upgrade, on the real packages.
- The variables refused at start and the WebView2 arguments, checked on packaged builds.

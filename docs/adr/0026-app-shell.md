# ADR 0026 — The app's shell and its bridge to the host

Date 2026-12-25 · Status accepted (owner approved the 1.0 design on 2026-12-12) · Spec
`docs/superpowers/specs/2026-12-12-nika-1.0-design.md` (4.1, 4.3 S17, S18) · Host and channel: ADR 0023 · Threat rows:
`docs/security-1.0.md`.

This ADR describes `nika-app` as built in epic E7, up to E7.3 Task 4. Linux and Windows are checked only by CI.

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

## Residuals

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

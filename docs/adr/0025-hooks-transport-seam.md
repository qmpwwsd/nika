# ADR 0025 — How Claude's hooks reach the host

Date 2026-12-22 · Status accepted (owner approved the 1.0 design on 2026-12-12) · Spec
`docs/superpowers/specs/2026-12-12-nika-1.0-design.md` · Host and channel: ADR 0023 · Threat rows:
`docs/security-1.0.md`.

This ADR describes the hook transports as built at the end of epic E1. Windows has not been checked with a real Claude.

## Context

- The host learns what an agent is doing from Claude's hooks, and it can hold a `PermissionRequest` while a person
  decides.
- Claude can deliver a hook as an HTTP post or by running a command. Neither was proven on every OS when E1 was built,
  so the host takes both behind one interface.
- A hook body is Claude's data, and any local process can try to send one.

## Decision

### One interface, two transports, one router

`HookIngress` hands each call to one `HookRouter`, with a way to answer it. Both transports are built and tested. **H1
is the default on every OS in E1.** There is no user setting; only a test build can pick H2.

Each agent gets the settings inline with `--settings`: one handler for each of the 11 events, with no `matcher` and no
`SessionStart`. The timeout is 600 s for `PermissionRequest` and 10 s for the others.

- **H1, HTTP.** `http://127.0.0.1:<port>/hook/<Event>`, with the header `X-Nika-Hook: $NIKA_HOOK_TOKEN` and that name
  in `allowedEnvVars`. The host listens on a random loopback port: 16 workers, a queue of 64 (when full the connection
  is closed and logged), 2 s for the head, 10 s for the body, 2 s for a write, at most 32 header lines, 8 KiB of head
  and 1 MiB of body. It checks, in this order: head, path, method, `Host`, `Origin`, `Sec-Fetch-*`, token, content
  type, length, `Transfer-Encoding` (refused), size. Only then does it read the body. An accepted hook is answered
  `200` with `{}`. The log takes at most one refusal line in 10 s for all hook refusals together, a refused second hold
  included, with the count of those left out.
- **H2, command.** The absolute path of a trusted `nika`, with `args` `["hook", "<Event>"]` (the exec form, so no shell
  parses anything). `nika hook` needs `NIKA_HOOK_TOKEN` and `NIKA_AGENT_TOKEN`, connects to a running host and never
  starts one, says `hello` as `hook` and sends `hook.deliver`. It always exits 0 and prints nothing on an error. It
  waits up to 610 s for a held request and 10 s for any other.

### Tokens

Each agent has its own hook token and agent token, held in memory and given in its environment. The settings name only
the variable, so no token is on Claude's command line. Both are revoked when the agent ends.

On H1 the hook token is a bearer secret: it alone names the agent, and the sender's process is not looked at. The check
of the sender's process tree is H2 only (`docs/security-1.0.md`, HK-1).

### Status rows in E1

| Event | Status |
|---|---|
| agent started | Working (`start`) |
| `UserPromptSubmit`, `PreToolUse` | Working |
| `Stop` while background tasks run | Working |
| `Stop` with none, `StopFailure`, `Notification` of `idle_prompt` | Waiting |
| `PostToolUse`, `PostToolUseFailure`, `PreCompact`, `PostCompact`, other notifications | unchanged |
| `PermissionRequest` | unchanged (there is no "needs you" status) |
| `SessionEnd` | marked; the status changes when the process exits |
| process exit with code 0, or after `SessionEnd` | Ended |
| any other exit, or a failed spawn | Failed |

`Ended` and `Failed` are final. The reason shown is `start`, `hook:<Event>`, `exit:<code>`, `exit:signal` or
`spawn-error`.

### Holds

The host holds a `PermissionRequest` and no other event, at most one per agent. A second one is answered at once: `{}`
on H1, `conflict` `hook-pending` on H2, and it goes to the throttled refusal log. A hold ends in one of three ways, each answered `{}` and
logged as `hold_released`:

1. after 600 s (`timeout`);
2. when the agent ends (`agent-exit`);
3. when the host stops (`host-exit`); the host gives these answers 3 s.

`{}` decides nothing: Claude's own permission dialog is on screen while the request is held, and it stays.

A held H1 call leaves its worker for one parker thread. A held H2 call leaves its connection slot the same way.

### Limits of H2

1. A request frame over 1 MiB is dropped (the channel's frame cap). H1 takes a body of 1 MiB, so a body near that size
   passes H1 and not H2. The status then misses that event: nothing reads the screen for it.
2. An agent and its hooks have two channel connections together. A third `nika hook` at the same moment gets
   `conflict` `limit` and prints nothing.
3. A `nika hook` killed while its request is held leaves the hold until its timeout, as on H1.
4. **Windows:** the `args` form of a command hook is unverified. If Claude ignored `args` it would run `nika` alone,
   which is a usage error with exit 2, and Claude reads exit 2 as a refusal. H2 must pass a live check with a real
   Claude on Windows before it is ever chosen there.
5. An agent has at most one parked connection and two counted ones. A parked answer has a write limit of 2 s for the
   whole frame.
6. A parked client that never reads costs the one parker thread up to 2 s (one such call per agent). Two of them pass
   the 3 s the host gives its held calls at exit: a hold after them then gets no `{}`, and Claude asks by itself.
7. `shutdown` with `end_agents: true` answers a held request and then ends the agent without waiting, so `nika hook` may
   end before it hands the `{}` on.
8. `nika hook` finds the host by its own folders. The state folder comes from `XDG_STATE_HOME`, else from the home
   variable (`HOME` on Unix, `USERPROFILE` on Windows). On Unix the socket path comes from that folder, and on Linux
   also from `XDG_RUNTIME_DIR` when the path under it is too long. On Windows the pipe name comes from the user's SID,
   and no variable decides it; only when the host had to take another name does `nika hook` read that name from
   `pipe.name` in the state folder's `run/`. A Claude whose environment lost or changed the variable that applies then delivers
   nothing over H2, silently; on Windows that takes a host that had to take another name, because `nika hook` else
   falls back to the usual one. It also delivers nothing without the home variable, unless `XDG_STATE_HOME` and one of
   `NIKA_CONFIG_DIR` or `XDG_CONFIG_HOME` are set, because `nika hook` cannot work out its folders.

### Live check

Run with a real Claude 2.1.355 on macOS on 2026-12-22, on a test build:

- both transports delivered hooks, and the status followed them;
- Claude's own dialog was on screen while the request was held (seen on H2), and it stayed after the `{}` of a
  timed-out hold (seen on H1);
- a loopback hook did not go through `HTTP_PROXY`;
- a start dialog of Claude comes before any hook, so the row reads Working while that dialog is open
  in the agent's terminal; no operation of E1 shows that terminal or sends input to it (ADR 0023, operations);
- Windows was not checked.

## Alternatives

- **H2 only** — no listening port, but every hook starts a process, the frame cap is smaller than the body limit, and
  the Windows `args` form is unverified. Rejected as the only road.
- **A matcher per event** — less traffic, but a tool or notification type that nika does not list would be lost
  silently. Rejected: the router sorts.
- **A `SessionStart` hook** — it was never posted in the second spike, so nothing can depend on it. Not registered.

## Consequences

1. The router does not know which transport a call came by, so the default can change without touching status or holds.
2. Three checks on the owner's Windows PC are open and can change this: **W2** (HTTP hooks on Windows: the default
   transport and the settings shape there), **W3** (command hooks on Windows: only the shell form was tried, so whether
   H2 works there) and **W5** (what Claude does with a held `{}` answer: the releases).
3. Nothing answers a permission request today: every release sends `{}`. What a release sends is separate from how a
   hold is kept.

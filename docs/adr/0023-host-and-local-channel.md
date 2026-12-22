# ADR 0023 — One host per user and its local channel

Date 2026-12-22 · Status accepted (owner approved the 1.0 design on 2026-12-12; the Linux hardening pick was measured on
2026-12-15; a residual the owner accepted by name carries its date in the Residuals section) · Spec
`docs/superpowers/specs/2026-12-12-nika-1.0-design.md`, sections 3.3, 3.4 and 4.3 · Hook delivery: ADR 0025 · Threat
rows: `docs/security-1.0.md`.

This ADR describes the 1.0 host as built at the end of epic E1. It does not change the 0.x server.

## Context

- **nika 0.x** runs a server per app launch and reads agents from tmux. 1.0 runs agents itself, so one process must own
  their terminals and keep running while the CLI and the app come and go.
- **Three kinds of client** talk to it: the desktop app, the `nika` CLI and Claude's hooks. An agent can run the CLI
  too, and the host must know which agent it is, without trusting what the client says.
- **Single-user trust model** (rule 10): a process of the same user can read memory, environments and files that user
  owns, unless the OS stops it. The design raises the cost of the easy roads and names what stays open.

## Decision

### One host

- One host per user: `nika _host`, the same binary as the CLI. A CLI command that finds no host starts it with a fixed
  list of environment names that holds no secret. A command that carries `NIKA_AGENT_TOKEN` never starts one, and
  neither does `nika hook`.
- **Single instance.** The host takes an exclusive lock on `host.lock` in the state folder's `run/`. It refuses to start while
  `host.json` names a process that is still the same process (start time) and runs the same program. `host.json` (at
  most 4 KiB: pid, start, version, protocol, endpoint) is information only.
- The host checks the lock and the socket on a period. A replaced socket is bound again, and a replaced lock is taken
  again, each logged. A replaced lock that another process already holds stops the host. A missing or linked folder
  stops the host too, which never recreates it.

### The channel

- A Unix socket, or a named pipe on Windows. Each message is a 4-byte big-endian length and a JSON body of at most
  1 MiB; the length is checked before anything is allocated.
- `hello` is the first request and carries the protocol version and the client kind (`app`, `cli` or `hook`). A
  different major version is refused. The host reads requests strictly (an unknown field is refused); a client reads
  the host's output loosely, so a later minor version may add fields.
- Error codes: `invalid`, `forbidden`, `not_found`, `conflict` (with a reason word), `rate_limited`, `unavailable`,
  `unsupported`, `internal`.

### Where it listens

- **Unix:** `host.sock` in the state folder's `run/`. A path over 100 bytes moves to `nika/host.sock` under the
  per-user runtime folder (`XDG_RUNTIME_DIR` on Linux, the user's temporary folder on macOS). A runtime folder that is
  relative, holds `..`, or lies under a shared temporary folder is refused. When no path fits, the host does not start.
- **Windows:** `\\.\pipe\nika-<16 hex of sha256 of the user's SID>`, created as the first instance with remote clients
  rejected. If another process holds that name, the host takes `<name>-<16 random hex>` and writes it to `pipe.name` in
  its run folder. A client accepts the file only when the name is the base name plus that suffix.

### The client checks the server

Before it writes a byte, a client checks that the socket file is owned by its user (Unix), that the peer runs as its
user, and that the peer's program is the same file as its own. A program that cannot be read is never a pass. A client
that finds something else at the endpoint reports an error; it does not start a second host.

### Who is calling

The host drops a peer of another user before it reads from it. It pins the peer when it accepts the connection and
decides the caller at `hello` (spec 3.4 points 1, 2, 3 and 5):

- Each agent has a random `NIKA_AGENT_TOKEN`, held in memory and given to the agent in its environment. It is revoked
  when the agent ends.
- The host walks the peer's parents (Unix, at most 64 steps, matching pid and start time) or asks each agent's job
  (Windows). A chain that meets a live agent makes the caller that agent. On the channel, the agent token never
  establishes identity by itself: one that does not belong to the agent in the chain is `forbidden`. The hook port is
  different: there the hook token alone names the agent (ADR 0025). Mapping a caller to an agent by its controlling
  terminal (spec 3.4 point 2) is not built.
- A dead, reused or unreadable pid is `forbidden`, and so is a chain that cannot be followed to an end. A chain that
  reaches the host without meeting an agent is one of those.
- **App check:** a client that says `app` is the verified app only when its program is the realpath of `nika-app` beside
  the host's binary. The check is by path, not by hash.

Operations and who may call them in E1:

| Operation | Verified app | User (CLI) | Agent | Outside agent | Hook |
|---|---|---|---|---|---|
| `hello` | yes | yes | yes | yes | yes |
| `ping` | yes | yes | no | no | no |
| `status` | yes | yes | yes | yes | no |
| `shutdown` | yes | no | no | no | no |
| `agent.spawn` | yes | yes | no | no | no |
| `hook.deliver` | no | no | no | no | yes |

`Outside agent` (a Claude that nika does not run) is a seam only: the host does not detect one, so such a caller is
the user. An agent cannot call `agent.spawn`. `shutdown` while an agent runs is refused as `conflict`
`not-idle` unless the request says to end the agents.

### Limits (S7)

| Limit | Value |
|---|---|
| Connection threads | 32, of which 2 are kept for the app; up to 34 while refusals run |
| Connections per agent | 2, counted at accept; all clients whose tree cannot be read share one such count |
| Idle close | 60 s, never for the app |
| Refusal | 2 s; a connection for which no thread is free is closed unread |
| Request rate | 50 per second, burst 100, per caller |
| Write of a held hook answer | 2 s for the whole frame; any other write on the channel has no time limit |

A refused connection and a forbidden operation are each logged at most once in 10 s, with the count of those left out.
No log line holds a brief, a hook body, a path or a token. The only text a user chooses in a line is an agent's name
and model, both checked (`docs/security-1.0.md` HK-7).

### Hardening (S3 and S10)

- **Windows:** at start the host replaces the DACL of its process and threads, denying its own user the rights to read
  or write memory, duplicate handles, create threads or processes, suspend, and rewrite the DACL.
- **Linux:** the host stays dumpable (pick L2), and Yama carries the block on attach. Measured on GitHub
  `ubuntu-22.04` (not root, `ptrace_scope` 1):

| Probe | From | Host dumpable | Result |
|---|---|---|---|
| `readlink /proc/H/exe` | sibling | yes | ok |
| read `/proc/H/environ` | sibling | yes | ok |
| open `/proc/H/mem` | sibling | yes | `EACCES` |
| `pidfd_getfd` | sibling | yes | `EPERM` |
| `readlink /proc/H/exe` | descendant | yes | ok |
| read `/proc/H/environ` | descendant | yes | ok |
| open `/proc/H/mem` | descendant | yes | `EACCES` |
| `pidfd_getfd` | descendant | yes | `EPERM` |
| `readlink /proc/H/exe` | sibling | no | `EACCES` |
| read `/proc/H/environ` | sibling | no | `EACCES` |
| open `/proc/H/mem` | sibling | no | `EACCES` |
| `pidfd_getfd` | sibling | no | `EPERM` |
| `readlink /proc/H/exe` | descendant | no | `EACCES` |
| read `/proc/H/environ` | descendant | no | `EACCES` |
| open `/proc/H/mem` | descendant | no | `EACCES` |
| `pidfd_getfd` | descendant | no | `EPERM` |

  On macOS `proc_pidpath` of the host works from a sibling and from a descendant.
- **macOS:** none. The host applies no hardening of its own there (RES-8).

A non-dumpable host would hide its program from a sibling, so a client could not check the server (D1 is out). A
dumpable host already refuses a descendant's memory and handle reads under Yama, so L2 keeps the full program check on
every OS. `/proc/<host>/environ` stays readable, so the CLI starts the host with no secret in its
environment (`nika _host` run by hand keeps its shell's environment). When Yama is 0 or absent the host logs a notice at
start.

## Residuals

Each is accepted for 1.0, except the part of RES-9 that is not built yet.

| # | Residual | Why accepted | What would close it |
|---|---|---|---|
| RES-1 | **App check (S17).** A program that runs code inside `nika-app`, also by setting its environment at launch, passes. | Same-user injection; the path check cannot see inside the process. | An embedded hash does not close injection; only an OS boundary between the app and other programs of the user would. |
| RES-1a | Linux: a program that connects and then execs `nika-app` passes (owner, 2026-12-21). | Part of S17; Linux gives no exec marker for a socket peer. | A kernel exec marker for the peer. |
| RES-1b | macOS: a process that changed, by exec or pid reuse, between connect and accept is named as the new program (owner, 2026-12-21). Exec after accept is caught, by `proc_pidpath_audittoken`, which needs macOS 11. | Part of S17. | A peer identity taken at connect time, not at accept. |
| RES-1c | Linux without `SO_PEERPIDFD` (before 6.5): the host opens the peer by pid and checks its start time; pid reuse between connect and accept stays (owner, 2026-12-22). | Part of S17; failing closed would refuse every client on those kernels. | Requiring Linux 6.5. |
| RES-1d | Windows: the pid can be reused between reading the pipe client's pid and opening the process (owner, 2026-12-22). | Part of S17; the window is very short. | A process handle for the pipe client straight from the OS; none is known. |
| RES-2 | Every CLI call of the user shares one rate bucket, so one busy script can rate-limit the user's other commands. | The host cannot tell one user process from another safely; the app has its own bucket. | A bucket per peer process, with a bound on the number of buckets. |
| RES-3 | A host first started from inside an outside Claude session lives in that session's process tree (Linux: Yama lets an ancestor attach, or a subreaper above it; Windows: an outer job without breakaway). `NIKA_AGENT_TOKEN` covers only nika's own agents. | nika does not control the outside session. | Starting the host from a place outside every session, for example by the app or a login service. |
| RES-4 | **The Windows DACL is a speed bump.** Threads made after hardening keep the default DACL; `THREAD_GET_CONTEXT` and `THREAD_SET_THREAD_TOKEN` stay granted; a child made with another process as its parent leaves the agent's job; a handle opened before the DACL was set keeps its rights; a host started by another program has no DACL until this call; the debug privilege passes it. | Single-user trust model: the DACL only raises the cost. For later threads, restricting the token's default DACL broke anonymous pipes and starting children (measured). | A host run as a different account, or per-thread hardening of later threads (the DACL part only). |
| RES-5 | A caller that leaves its agent's process tree (`setsid`, `launchctl`, `systemd-run --user`, `schtasks`, a parent-process attribute) and keeps its token is refused: `nika` says the token in `hello`, and a token from outside every agent's tree is `forbidden`. One that also drops it (`env -u NIKA_AGENT_TOKEN`) is no longer seen as that agent, and gets the user's CLI rights (owner, 2026-12-12). So a shell that an agent leaves behind (a tmux server, for example) keeps the token and is refused until it unsets it. | The level of today's advisory tmux deny list, not a boundary (rule 12). | Running agents as another user or in a sandbox. |
| RES-6 | Linux with `ptrace_scope` 0 or no Yama: a same-user process, an agent included, can read the host's memory and copy its descriptors. | An agent can then attach to its sibling agents too. | Yama at 1 or more, which the user sets. |
| RES-7 | Windows: an agent's process, a child of the host, runs for a moment before it is in its job, because the terminal library cannot start a child suspended. A process started in that moment is in the host's job and in no agent's. | It fails closed: the peer check refuses it. | Starting the child suspended. |
| RES-8 | macOS: the host adds no protection against a same-user process, an agent included, that tries to read its descriptors, memory or environment. Its memory holds the agents' tokens. Its environment holds only the keep list when the CLI started it; `nika _host` run by hand keeps its shell's environment. What the OS itself refuses there was not measured. | Single-user trust model; the same tokens are also in the agents' environments. | The hardened runtime without `get-task-allow` (spec 4.3 S3), which would need a signed build. |
| RES-9 | Unix: at an agent's end, and at its own stop, the host only closes the agent's terminal. A child of the agent that ignores the hang-up (`SIGHUP`) or has detached from the terminal survives. On Windows the jobs end it, except a process outside the agent's job (RES-4, RES-7). | Accepted only for a child that left the agent's process group: the host signals nothing outside that group. The rest is not built yet: spec 3.5 (End, step 3) has the host send `SIGHUP`, then `SIGKILL`, to the agent's own process group after claude exits. | That signal to the group, for a child that stayed in it (Linux and macOS). For one that left it, a boundary of the OS that holds every descendant, for example a cgroup per agent on Linux; none is known for macOS. |

## Live check

Run with a real Claude 2.1.355 on macOS on 2026-12-22, on a test build. The host ran Claude with its settings inline; a
brief that starts with `-` reached it. Hooks reached the host over the loopback port and, through `nika hook`, over the
channel. When the host was stopped, each Claude ended with it, and the state folder held no brief text and no run of 64
hex characters. Windows was not checked.

## Alternatives

- **A separate `nika-host` binary** — two files to ship, sign and keep at one version, and the client's program check
  would compare with a second path. Rejected.
- **HTTP on loopback for the channel** — any local user can connect to a port, and the host could not read the peer's
  user or process from it. A socket and a pipe give both. Rejected (hooks use a loopback port for their own reason, ADR
  0025).
- **Trusting `host.json`** — any process of the user can write it. It only tells a starting host to look at one process,
  which it then checks itself. Rejected as proof of anything.
- **L1** (non-dumpable host, clients check less on Linux) — under Yama the descendant is already blocked, and L1 would
  leave a fake listener on Linux undetected. Rejected.
- **L5** (choose L1 or L2 at start by `ptrace_scope`) — doubles the test matrix, and with Yama at 0 an agent can attach
  to its sibling processes anyway. Rejected.

## Consequences

1. The CLI, the app and the hooks share one protocol and one place that decides identity and rights.
2. A new op must be added to the caps table, which refuses by default.
3. An outside Claude is treated as the user, because the host does not detect one; the spec's `outside-agent` rules are
   not in force.
4. The app check needs `nika-app` beside the host's binary; without it no caller is the verified app, so `shutdown` is
   refused to everyone.
5. A later spawn epic must refuse as `invalid` a brief that does not fit a Windows command line (about 32,767
   characters). The brief is Claude's own argument and may be up to 64 KiB.

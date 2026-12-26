# ADR 0028 — Cross-platform file safety and the config store

Date 2026-12-22 · Status accepted for what is built (the owner approved the 1.0 design on 2026-12-12 and chose on
2026-12-22 how network folders, the saved agent limit and an unusable config file are treated); the rule wording at the
end was accepted on 2026-12-23 · Spec `docs/superpowers/specs/2026-12-12-nika-1.0-design.md`, sections 3.11, 4.2 and
4.3 · Threat rows: `docs/security-1.0.md`, "Files and config".

This ADR describes the file layer and the config store of the 1.0 host at the end of epic E2. It does not change the
0.x server.

## Context

- **nika reads and writes files that agents can write.** An agent runs as the same user. It can put a link, a pipe or a
  huge file where nika reads, and it can swap a folder while nika writes.
- **Three operating systems.** Unix has modes, links and `O_NOFOLLOW`. Windows has ACLs, junctions and other reparse
  points, alternate streams, device names and short names, and it compares names without case.
- **0.x did this in Node, for macOS and Linux** (`src/fsafe.js`, `src/fwrite.js`, rules 9 and 11). 1.0 does it in Rust
  and adds Windows.
- **Single-user trust model** (rule 10): a process of the same user can already read and delete the user's files. The
  checks stop mistakes, other users and the easy roads. They are not a boundary against a program of the same user.

## Decision

### Modules

All file access that depends on the OS is in `nika-platform`.

| Module | What it does |
|---|---|
| `fsrules` | The rules for names, paths, folder modes and owners as pure functions. The Windows rules are compiled and tested on every OS. |
| `safe_read` | Reads through a checked handle: a regular file, one link, the wanted owner; a size limit on each read. |
| `private_fs` | nika's own folders (0700, or a user-only DACL on Windows) and files (0600), written through a temp file and a rename. |
| `project_fs` | Writes into a user's project. |
| `backup` | A byte copy of a project file before it is written, and pruning of old backup folders. |
| `trust` | Whether a path can be handed to an agent: no other user can swap anything on its chain of folders. |

### Reads

- The last part of a path must not be a link (Windows: any reparse point). A pipe is opened without blocking and
  refused. A second hard link is refused.
- The checks run on the open handle, and every read goes through that handle.
- A link in a folder on the way **is followed**. The caller checks the folders.
- A link to a folder, given with a separator at its end, is judged as the folder it leads to on Unix, and as the link
  itself, which is refused, on Windows.

### Project writes

1. The root is a real folder of the user that others cannot write (on Windows only the owner is checked, RES-12).
   What is kept is its real path.
2. Every folder from the root down is checked before a byte is written. A missing one is made with mode 0755.
3. An existing target must be a regular file with one link, owned by the user.
4. The bytes go to a new temp file, are flushed and renamed over the target. On Windows a rename that meets a held file
   is tried 4 times, 50 ms apart.
5. After the rename the target must still be below the root, and it must be the file nika wrote. Otherwise the write
   fails with `FsError::Escaped`, the 1.0 counterpart of 0.x `ESYMLINK`. **Only the file nika wrote is removed**, and
   only when it can be recognised (Unix: device and inode; Windows: volume and file id). Anything else at the target
   stays, and the written file may then be outside the project.

A write that fails after nika made folders on the way leaves those empty folders there.

A project folder that the group can write is accepted only on Linux, and only for the user's primary group. One that
others can write is never accepted. On Unix an existing file keeps its permissions minus group and other write. A new
private file is 0600 and a new shared file 0644.

The first operation that writes into a project is `skills.apply` (E3.2). There `Escaped` becomes the conflict
`file-refused` with `why: "escaped"`, or a success with a note when the file holds the new text.

### Backups

Each write gets a folder `<state>/backups/<project key>/<UTC time>/` (with `-1` to `-99` when the name is taken). A file
over 1 MiB is refused, and then the caller must not write. Pruning keeps 10 folders and removes only real folders of the
user whose name is such a time. It never follows a link.

### The trusted chain

A path that goes into an agent's environment, arguments or settings must not be swappable by another user.

- **Unix:** each entry belongs to the user or to root and is not group- or world-writable. On Linux, a folder that only
  the user's own primary group can also write is accepted (owner decision: with a umask of 002 the state folder of an
  ordinary desktop is such a folder).
- **Windows:** each entry is owned by the user, SYSTEM, Administrators or TrustedInstaller, is no reparse point, and its
  DACL lets nobody else delete it or change its rights or owner. The program and its folder also let nobody else add or
  write anything.

### Decisions on the way

| # | Decision |
|---|---|
| D-1 | nika's own files keep the writer of epic E1. The one change: on Windows its rename is retried while a file is held. New data reads go through `safe_read`, which also refuses a hard link. |
| D-2 | On Unix a project key is made from the real path's text as it is, as in 0.x, so migrated per-project settings stay valid. Only Windows folds the case and the `\\?\` prefix. |
| D-3 | On Windows a file is the user's when its owner is the user. An elevated nika also accepts the Administrators group, which its new files get as owner. A nika that is not elevated refuses such a file. |
| D-4 | A test hook runs between the folder checks and the temp file, so a swap test needs no racing thread. |
| D-5 | A name from data follows one rule set. `\` is refused on every OS, so a project path means the same on all three. |
| D-6 | One store reads and writes `config.json`. Each feature owns some top-level keys. Shared code uses no feature, and a domain never uses the store. |
| D-7 | Version 2 keeps the 0.x key names and shapes, and adds `version` and `terminal`. A 0.x nika that reads it drops those two with a warning. |
| D-8 | A config file nika cannot use is loaded as defaults with a warning and is never replaced. 0.x replaced a garbage file at its next write; 1.0 does not. |
| D-9 | A `version` other than 2 is such a file, so an older nika never overwrites a newer one's file. |
| D-10 | A migration that drops a setting gives one notice. One that could not carry a setting over also gives a second notice, and its warnings. They come with every `settings.get` and `projects.list`, from any host, until the app answers `notices.seen`; `nika projects list` prints them. A migration at host start writes the log line `config_migrated` and, when there are warnings, `config_warnings`. |
| D-11 | The per-project settings operations answer a project's own values only. The value in effect (project over global) is computed by the part that uses it. |

### Config files and their states

`config.json` (at most 256 KiB, 0600 in the config folder):

| What is there | Read | Write |
|---|---|---|
| nothing | defaults | creates the file |
| a version 2 object | each bad value replaced by its default, each unknown key dropped, with warnings | replaces the file |
| a link, another owner, not a regular file, not a JSON object, another `version` | defaults and a warning | `unavailable` |
| over 256 KiB | defaults and a warning | `conflict`, reason `config-full` |
| a change that would make it over 256 KiB | — | `conflict`, reason `config-full`; exactly 256 KiB is written |
| a JSON object with no `version` (0.x) | migrated, see below | after the migration |

A change is applied under one lock: the file is read again, changed and written. A change that alters nothing writes
nothing. A change that the readers would drop or replace is refused as `invalid`.

`kinds.json` (the user's agent kinds beside the 7 built-in ones) has version 1, is at most 64 KiB and holds at most
32 kinds. A missing file lists the built-in kinds only, with no warning, and the first save creates it. On load a bad
entry is dropped with a warning, and only the first 32 entries are read. A save replaces the whole list and is refused
as `invalid`, with nothing written, when it holds more than 32 entries or a bad one. A file that is unsafe, too large,
not an object with a `kinds` list or of another version lists the built-in kinds only, with a warning; a save over it
answers `unavailable` and it is never replaced.

A save of `config.json` or `kinds.json` is not reported as failed once it is on disk: when only the sync of the folder
fails after the rename, the file is read again, holds the new content, and the write counts as done (after a power loss
the old content can be back).

The templates folder lists at most 50 names, in byte order, of regular single-link files of the user with a valid name.
A folder that is missing, linked or unreadable lists none.

### The 0.x migration

The user's one host, once it holds that place, reads `config.json` once at start. A JSON object with no `version` is a
0.x file:

1. A byte copy goes to a new folder under `<state>/migration/`.
2. Version 2 is written over the file. Settings that no longer exist (`fit`, `panePlacement`) are left out. A saved
   agent limit is kept.
3. If the copy or the rewrite fails, the file stays as it was, writes are refused, and the process tries no 0.x file
   again. A file the user then fixes or removes is judged as what it is. In the rewrite, when only the sync of the
   folder fails after the rename, the file is read again, holds the new content, and the write counts as done (after a
   power loss the old content can be back).

What a migration has to tell is kept in `<state>/migration/notice.json` (0600), written after the new `config.json` is
in place: `{ "v": 1, "dropped": <bool>, "warnings": [<text>] }`, at most 51 lines and 64 KiB. It is read through the
safe reader and every line is cleaned. `settings.get` and `projects.list` say it until the app's `notices.seen` removes
the file; only the app may call it, and twice is fine. Reading the settings or adding a project does not end it. A later
migration puts its own warnings in the place of the old ones and keeps that a setting was dropped. A file nika cannot
use gives the general notice with no detail; `notices.seen` removes only a regular single-link file of the user, else it
answers `unavailable` and the notice stays. When the file cannot be written, the running host tells the notice from
memory.

A write of `config.json`, `kinds.json` or `notice.json` that fails writes one log line,
`write_failed file=<name> why=<code>`, with no path and no text of the system.

A 0.x file that appears later (a 0.x nika saved it) is migrated at the next read, in the running host, with its own
copy. That migration writes no log line.

### Projects and the host's folders

- A project is added only from the app's folder picker or `nika projects add <dir>`. It is stored as its real path and
  named by its key.
- A network path is refused from its text before any file call, because on Windows asking a server for a file sends it
  the user's password hash. The resolved path is judged again.
- `agent.spawn` takes a project's key and judges the listed folder again. A project that is not listed, or whose folder
  is gone, is not a folder, has another key or is refused, answers `not_found`. The judgement comes before the start
  (RES-29).
- At start the host judges both of its top folders before it makes anything. On Windows a network path or a `.` or `..`
  part stops the start with a message that names the four variables.
- nika sets its two top folders to mode 0700 on macOS and Linux, also when the user had made one stricter (0500);
  0.x changed no mode.

## Alternatives

- **One `std::fs` path for each OS with no pure rule layer** — the Windows rules could then be tested only on Windows.
  Rejected.
- **The `cap-std` crate** — a new dependency, which the owner's crate list does not hold. Rejected.
- **ACL checks of Windows project folders** — the design asks for the reparse point and owner checks only. Not built
  (RES-12).
- **Lowercasing Unix project keys** — would break every key 0.x wrote. Rejected (D-2).
- **Keeping a byte copy of a garbage config and then replacing it** — the owner chose instead that nothing is saved
  until the user fixes the file.

## Consequences

1. With a garbage, oversize or newer config file nika runs on the defaults and cannot save until the file is fixed or
   removed.
2. A network folder cannot be a project. A Windows user whose profile is on a share cannot start the host.
3. A nika that is not elevated refuses a file the Administrators group owns, for example one made by an elevated shell
   (spec 4.2, known edge).
4. An operation that shows or copies a project file reads it with `ProjectRoot::read`, which walks the folders like the
   write does, and a backup takes the bytes of that read (built in E3.2).
5. On Windows the DACL of a replaced project file is set on the new file as it was. Entries the folder gives now are not
   added, so a write never lets in more people (built in E3.2, RES-13).
6. A restore of a failed change must treat an empty original by itself (RES-17), treat an I/O error as "the new content
   may be there", keep the old mode, and never overwrite a newer save.

## Residuals

Swaps during a write. Each needs a process of the same user at the right moment.

| # | What can still happen |
|---|---|
| RES-1 | A swap after the last check of the written file is not seen (0.x T8). It needs write access to the project folder. |
| RES-2 | A folder swapped for a link before the rename: a same-named file in the linked folder is replaced, then removed by the check. A process that can make the swap can delete that file itself. |
| RES-3 | A folder moved away during the write can keep the temp file with all bytes. The write answers an error. |
| RES-4 | A swap undone before the check can leave the written file outside. The write answers `Escaped`. |
| RES-5 | A third swap between the two checks after the rename can still give success with the bytes outside. |
| RES-6 | A swap while a folder is made can leave an empty folder outside, or set mode 0755 on a same-named outside folder. |
| RES-7 | Unix compares and unlinks an escaped file by path, so a swap between the two removes what was put there. |
| RES-8 | A file system can give a freed inode number to the next file (ext4 does), so another process's new file at the target can be taken for nika's and removed. The write still answers `Escaped`. |

Reads, and Windows.

| # | What can still happen |
|---|---|
| RES-9 | A project read checks every folder before and after it, and the path must still name the open file. On Unix a program that can write the project and makes three swaps at the right moments can still have nika read a file outside it: one of the same user, with one name. nika shows the bytes to that user only. |
| RES-10 | A mapped drive letter or a linked parent folder can reach a network host before the real path is judged. |
| RES-11 | Windows compares paths in lower case. That folds more letters than NTFS does (the Kelvin sign), and a case-sensitive folder can hold a sibling of the root that passes. Rare scripts can differ too. |
| RES-12 | Windows project folders get no "open to others" check of their ACL. |
| RES-13 | A change that someone makes to the mode or the DACL of a project file between nika's read of it and the rename is lost. On Windows a file with no DACL at all, open to everyone, gets the ACL of its folder. |
| RES-14 | On Windows the bytes can stay outside although the answer is `Escaped`, when the escaped file cannot be opened or another process holds it without delete sharing. |
| RES-31 | A project folder swapped for a link before a listing opens it, and put back before the second check, gives the names and kinds of what the link leads to, never the content. |
| RES-32 | When a rename fails on Windows and the old DACL denies delete, a temp file with the new bytes and that DACL can stay beside the old file. |
| RES-33 | A plugin's folder in Claude's cache is judged by its real path before and after each read. A swap for a link that is put back before the second look is not seen, as in 0.x. |
| RES-34 | A save by another program between the second read of `skills.apply` and its rename is replaced. The backup holds the bytes of the first read, not that save. A removal in that window is undone too: the file (and its folder) is made again. |

Other file systems, and file permissions.

| # | What can still happen |
|---|---|
| RES-15 | On macOS and Linux a replaced project file loses its own POSIX ACL. Only the mode is kept. |
| RES-16 | On Windows a FAT volume may give a renamed file another number, so a good write could answer `Escaped` (not verified). |
| RES-17 | On exFAT and FAT32 on macOS a write of zero bytes answers `Escaped` although the file is there. |

The trusted chain.

| # | What can still happen |
|---|---|
| RES-18 | Only the program and its folders are judged, not a library beside it that has a loose ACL. |
| RES-19 | On Linux the primary-group exception also passes a primary group that several users share, a folder with a POSIX ACL (the group bits are then the ACL's mask), and a process started under another group. |
| RES-20 | On Windows the right to write attributes is judged on the program and its folder only. Whether it lets another user set a reparse point on a folder that is not empty is not settled. |

`config.json`, `kinds.json`, the migration and `hidden.json`.

| # | What can still happen |
|---|---|
| RES-21 | A hand-edited invalid value or unknown key is warned about on load and dropped from disk by the next write that changes something. |
| RES-22 | There is no lock between processes: a hand edit between nika's read and its rename is lost, and the last save wins. |
| RES-23 | A 0.x nika beside 1.0 writes the file without `version` and `terminal`, so 1.0 migrates it again (one more copy; `terminal` is back to its defaults). The migration takes `fit` and `panePlacement` out of the file both versions share, so a 0.x nika beside 1.0 runs with `fit.mode` `auto` and `panePlacement` `beside`, whatever the user had chosen. |
| RES-24 | A save by a 0.x nika between 1.0's read and its rewrite during a migration is lost, and it is not in the copy. |
| RES-25 | The copies of 0.x files are never pruned: one per migration, and one per start while the rewrite keeps failing, at most 256 KiB each. |
| RES-26 | The entry of a new backup or copy folder is not synced to disk. A killed process loses nothing; after a power loss there is no guarantee. |
| RES-27 | A hand-made 0.x file with no `limits.maxAgents` gets the new default 5, not 3. |
| RES-28 | `kinds.save` writes the whole file, so an entry the load dropped with a warning, an entry past the 32nd and an unknown top-level key are gone after the next save, with no copy. |
| RES-30 | Closed by E7.3: the notice of a migration is kept in `notice.json` until the app has shown it. What is left: a host that dies after the new `config.json` is in place and before `notice.json` is written tells nobody, and so does one that cannot write that file and ends first. The byte copy and the log lines `config_migrated`, `config_warnings` and `write_failed` stay. |
| RES-35 | A 0.x nika and 1.0 change the same `hidden.json` with no lock between them, so a save of one can lose a save of the other. The window is short, because 1.0 reads again before each write. Only removed rows are touched. |

Starting an agent.

| # | What can still happen |
|---|---|
| RES-29 | `agent.spawn` judges the folder before the start, not at it. A process of the same user that swaps a link in at that moment makes the agent start in the folder the link leads to. A folder that goes away in the last moment makes it start in the user's home folder, with no error, because the terminal library falls back to it (on Windows, with no usable `USERPROFILE`, it starts in the host's working folder). A project is its path: another folder that is moved to the listed path is taken as the project. |

## Rule wording

Accepted by the owner on 2026-12-23 and added to `rules/project-rules.md`; the migration notice in rule 4 and the login
entry in rule 11 on 2026-12-26. The 0.x text of each rule stays in force for the 0.x code; each block below stands after
it, in the same rule.

**Rule 4, addition.**

> **1.0.** The read list above holds for the host without the tmux tags and the pane capture, and with the Windows
> paths. For its config and file layer it is: its own `config.json` and `kinds.json`; its own migration notice,
> `<state>/migration/notice.json`; the files in its `templates/` folder, each opened to check that it is a regular
> single-link file of the user; a project file, to back it up before a write; and the folders and files that the path
> and trust checks look at.

**Rule 8, addition.**

> **1.0.** All paths come from `nika-platform::paths`. Home is `HOME` on Unix and `USERPROFILE` on Windows. The config
> folder is `${NIKA_CONFIG_DIR || XDG_CONFIG_HOME || <home>/.config}/nika` and the state folder
> `${XDG_STATE_HOME || <home>/.local/state}/nika`, on every OS. A value that is empty or not absolute counts as unset.

**Rule 9, addition.**

> **1.0.** Every file an agent can write is read through `nika-platform::safe_read` or `private_fs`: no link (Windows:
> no reparse point) as the last part, no blocking on a pipe, the user's own file, a size limit, and for data reads one
> hard link. Folders on the way are checked by the caller; no project file is shown or copied before they are. Ids are
> validated in `nika-kernel`, and display text passes `clean()` or `clean_block()`.

**Rule 11, addition.**

> **1.0.** nika writes its own files only through `private_fs` (0700 folders and 0600 files; on Windows a user-only
> DACL) and project files only through `project_fs`, after a backup. The one exception is the login entry, which the
> autostart library writes when the user switches Start at login on. A project write checks every folder from the root
> down, goes through a temp file and a rename, and afterwards the target must be the written file and below the root,
> else the write fails (`Escaped`); only the file nika wrote is removed. `config.json` has version 2 and at most 256
> KiB; a 0.x file is migrated with a byte copy in the state folder. A `config.json` or `kinds.json` that is unsafe, too
> large, garbage or of an unknown version loads as defaults and is never replaced.

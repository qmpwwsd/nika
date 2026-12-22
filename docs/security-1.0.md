# nika 1.0 security: threats of the host channel and the hooks

This table covers the 1.0 host as built at the end of epic E1: the local channel (ADR 0023) and hook delivery
(ADR 0025). `docs/security.md` stays the table of 0.x.

## Trust model

One user on one machine. Every process of that user is trusted as far as the OS trusts it: it can read the files and
environments the user owns. nika keeps other users out of the channel and of its files. The hook port is open to every
local process: nika refuses one that has no token, another user's included, but that process can still connect. nika
keeps browsers out of the hook port and raises the cost of an agent acting as something else. It is not a sandbox. The
accepted residuals are listed in ADR 0023 and, for the hook listener, below.

A test marked with an OS runs only there. "none" means no test covers that part.

## Channel

| # | Threat | Mitigation | Tests |
|---|---|---|---|
| CH-1 | A fake listener sits at the socket path and waits for clients. | Before a byte is written the client checks the socket's owner, the peer's user and the peer's program. It never starts a second host over what it finds. | `neg_fake_listener_gets_zero_bytes`, `neg_a_foreign_socket_is_refused_and_starts_no_host` (Unix), `neg_status_refuses_a_fake_listener_and_starts_nothing`, `neg_socket_file_of_another_owner` (Unix) |
| CH-2 | The socket or the lock file is swapped under a running host. | The host checks both on a period, takes them again, or stops. It never recreates a missing or linked folder. | `neg_socket_swap_is_rebound_within_the_check_period` (Unix), `neg_lock_swap_is_relocked`, `neg_host_that_cannot_relock_exits`, `neg_host_whose_run_folder_is_removed_exits` (Unix), `neg_host_whose_lock_becomes_a_link_exits` (Unix) |
| CH-3 | A second host starts while the first still runs (split brain). | `host.lock`, and a refusal to start while `host.json` names a live host. | `pos_second_host_exits_0_while_the_lock_is_held`, `neg_second_host_refuses_while_host_json_names_a_live_host`, `neg_claim_gives_none_while_host_json_names_a_live_host`, `pos_host_json_naming_a_dead_pid_does_not_block` |
| CH-4 | Another user takes the pipe name (Windows) or prepares the fallback socket folder (Unix). | The first pipe instance or a random suffix in `pipe.name`; remote clients rejected; no socket under a shared temporary folder. | `pos_s19_squatted_pipe_name_gets_suffix_and_clients_find_it` (Windows), `neg_pipe_name_file_is_ignored_unless_it_extends_the_base` (Windows), `neg_pipe_rejects_remote_clients_flag_is_set` (Windows), `neg_no_socket_path_under_shared_tmp` (Unix), `neg_a_runtime_dir_in_the_shared_tmp_counts_as_none` (Unix), `neg_peer_of_another_owner_is_dropped_unread` |
| CH-5 | A client exits or forks after it connects, or its pid is reused, so the host names the wrong process. | The peer is pinned at accept; a dead, younger or unreadable process is `forbidden`. Residuals: ADR 0023 RES-1b to RES-1d. | `neg_s1_dead_reused_unresolvable_or_token_only_is_forbidden`, `neg_connect_then_exit_is_not_alive`, `neg_a_walk_that_reads_another_start_than_the_pin_is_unresolved`, `neg_parent_younger_than_its_child_is_unresolved`, `neg_a_process_that_started_after_the_accept_is_not_the_peer` |
| CH-6 | A process uses a token it stole, from outside that agent. | On the channel, the agent token never identifies by itself: it must belong to the agent the process tree names, and `nika` says the one it holds in its `hello` (ADR 0023 RES-5). | `neg_agent_chain_with_another_agents_token_is_forbidden`, `neg_root_chain_with_any_token_is_forbidden`, `neg_a_token_that_is_not_the_agents_of_the_tree_is_forbidden`, `neg_cli_with_a_token_outside_every_agent_is_refused`, `neg_cli_with_a_malformed_agent_token_says_so_and_starts_no_host`, `neg_cli_with_a_malformed_agent_token_asks_a_running_host_nothing`, `pos_status_inside_an_agent_with_its_own_token_is_served` |
| CH-7 | Agents use up the connections or flood the host, and the app cannot get in. | 32 threads with 2 kept for the app, 2 per agent, idle close, 50 requests a second per caller. All CLI calls share one bucket (ADR 0023 RES-2). | `neg_a_client_that_is_not_the_app_cannot_take_more_than_30_slots`, `pos_s7_the_app_gets_in_while_32_agent_connections_are_tried`, `neg_an_agent_that_never_says_hello_holds_at_most_2_slots`, `neg_connections_with_an_unresolved_tree_share_one_count_of_2`, `neg_the_33rd_connection_is_closed_unread`, `neg_idle_non_app_connection_is_closed`, `neg_rate_limit_is_per_caller` |
| CH-8 | An oversize or malformed frame. | The length is checked before anything is allocated (1 MiB); requests are read strictly. | `neg_frame_over_1_mib_is_refused_before_the_body`, `neg_oversize_frame_closes_without_answer_and_host_serves_next`, `neg_frame_cut_short_ends_the_connection_and_host_serves_next`, `neg_frame_that_is_not_an_object_is_invalid` |
| CH-9 | A same-user process reads the host's descriptors, memory or environment. | Linux: Yama on attach, and no secret in the environment of a host the CLI starts (`nika _host` run by hand keeps its shell's environment). Windows: a DACL that denies the user (a speed bump, ADR 0023 RES-4). Linux with Yama off: only a notice at start (RES-6). | `neg_s3_descendant_cannot_take_fds_or_memory` (Linux), `neg_host_environ_holds_only_keep_list_names` (Linux), `neg_s3_child_cannot_open_the_host_for_dup_handle` (Windows), `neg_s3_a_process_without_the_debug_privilege_cannot_read_the_memory_of_a_real_host` (Windows), `pos_a_linux_host_that_yama_does_not_guard_gets_a_notice`; macOS: none, the host adds no protection of its own there (ADR 0023 RES-8) |
| CH-10 | A process poses as the app to get the app-only operations. | The client must say `app` and run `nika-app` beside the host's binary, checked against the process pinned at accept. Residuals: ADR 0023 RES-1 to RES-1d. | `neg_app_client_with_another_exe_is_a_plain_user`, `neg_no_app_exe_means_no_verified_app`, `pos_app_beside_the_host_binary_is_the_verified_app`, `neg_a_program_started_after_the_accept_is_not_verified` (Unix), `neg_connect_then_exec_the_app_is_not_the_verified_app` (macOS; ignored on Linux, ADR 0023 RES-1a); code injected into the app: none, accepted |

## Hooks

| # | Threat | Mitigation | Tests |
|---|---|---|---|
| HK-1 | Another local process forges a hook. | A secret token per agent. On H1, the default, it is a bearer secret and nothing else about the sender is checked: its process is not looked at. On H2 the host also takes a `hook.deliver` only from a hook client of that agent. A stolen token on H1 is an accepted limit (below). | `neg_h1_wrong_or_missing_token_is_403`, `neg_a_token_the_table_does_not_know_is_403_and_changes_nothing`; H2 only: `neg_hook_deliver_with_another_agents_token_is_forbidden`, `neg_hook_deliver_from_a_user_or_agent_caller_is_forbidden`, `neg_hook_client_outside_any_agent_is_forbidden`; a stolen token on H1: none |
| HK-2 | A web page posts to the hook port, also through DNS rebinding. | `Host` must be the loopback address and port; any `Origin` or `Sec-Fetch-*` header is refused, before the token is looked at. | `neg_h1_foreign_host_is_403`, `neg_h1_localhost_host_is_403`, `neg_h1_any_origin_or_sec_fetch_is_403`, `neg_h1_a_foreign_host_is_refused_as_host_before_the_token_is_looked_at`, `neg_h1_an_origin_or_sec_fetch_header_is_refused_before_the_token_is_looked_at` |
| HK-3 | Slow clients or held requests use up the hook workers. | Deadlines per phase, a bounded queue, held calls leave their worker. These bound what one slow client or one hold costs; they do not stop a flood of connections (see "Accepted limits of the hook listener"). | `neg_s7_slow_client_is_cut_at_2_s`, `neg_s7_drip_fed_headers_are_cut_at_the_header_deadline_not_per_byte`, `neg_s7_slow_body_is_cut`, `neg_h1_a_full_queue_closes_the_connection_with_no_answer_and_logs_busy`, `pos_parked_holds_free_their_workers`, `pos_s7_another_agents_stop_is_answered_within_100_ms_while_16_holds_are_open`, `neg_a_parked_client_that_never_reads_does_not_hold_up_another_agents_answer` |
| HK-4 | One agent asks for many holds. | One hold per agent; the next is answered at once. | `neg_s7_second_hold_of_one_agent_is_answered_at_once`, `neg_h2_second_hold_is_hook_pending`, `neg_a_second_permission_request_is_refused_at_once_while_the_first_stays_parked` |
| HK-5 | Agents are handed a `nika` path in a folder someone else can write. | Every folder of the path must belong to the user or root and not be writable by others (on Linux the user's own primary group may write a folder), else the spawn is refused. On Windows the real path of the program is judged: each entry's owner, no junction or other reparse point, and no right for another user to swap it (on the program and its folder, also none to add or write a file). | `neg_untrusted_nika_folder_refuses_spawn` (Unix), `neg_the_real_check_refuses_a_world_writable_state_folder` (Unix), `neg_a_path_to_nika_that_is_not_trusted_is_unavailable_and_leaves_no_record`, `neg_windows_trusted_chain_refuses_a_folder_others_can_delete` (Windows), `neg_windows_trusted_chain_refuses_a_last_folder_others_can_add_files_to` (Windows) |
| HK-6 | A shell parses the command of a command hook. | The exec form: the absolute program and its arguments, no shell; a relative path gets no handler. | `pos_s12_h2_settings_use_the_exec_form_with_args`, `neg_h2_relative_nika_path_is_refused`, `pos_s12_h2_from_a_folder_with_a_space` (on Unix it puts no space in the command path); Windows with a real Claude: none, unverified (ADR 0025) |
| HK-7 | A hook body, a brief or a token reaches the log. | Log events hold ids, numbers, constant words and two values the user chooses when an agent is spawned: `name=` (1 to 40 of `a-z`, `0-9` and `-`, the first not `-`) and `model=` (`claude-` and 3 to 60 of the same characters, or a known alias, either with `[1m]`). The request head prints its token as hidden. | `neg_s22_log_and_state_hold_no_hook_body_brief_or_token_after_a_canary_session`, `neg_s22_the_token_of_a_parsed_head_is_not_in_its_debug_text`, `neg_no_event_has_a_field_for_runtime_text`; the checks on the two chosen values: `neg_agent_name`, `neg_model_id` |
| HK-8 | A hook arrives after its agent ended. | The tokens are revoked when the agent ends, and an ended agent is not changed. | `neg_h1_revoked_token_is_403`, `neg_hook_for_an_ended_agent_changes_nothing`, `neg_the_tokens_of_an_agent_that_ended_find_no_agent_even_unrevoked` |

## Accepted limits of the hook listener

- **The port can be kept busy.** Any local process, another user's included, can connect to the loopback port without a
  token. The listener has 16 workers and a queue of 64 connections; a silent client keeps a worker for up to 2 s (the head
  deadline; a holder of a valid hook token, up to 10 s more for the body), and a connection that finds the queue full is
  closed unread. There is no limit per client and no rate limit on this port. A process that keeps connecting can so
  delay or drop real hooks. A dropped status hook leaves the agent's status behind until a later hook or the process
  exit. A dropped `PermissionRequest` is not held: the host never sees it and decides nothing, and it stays with Claude's
  own dialog in the agent's terminal, which nika has no way to show (what Claude does on a closed connection was not
  tried with a real Claude). Accepted: local only, no data and no right is gained,
  and nothing is approved by it. What would close it: a limit for each peer, which needs a way to tell who opened a
  port connection and a bound on the number of peers, stops another user and a process of the same user. A transport that only the user can connect to
  stops other users, not a process of the same user. Test: the full queue,
  `neg_h1_a_full_queue_closes_the_connection_with_no_answer_and_logs_busy`; a flood from another process: none.
- **A stolen hook token (H1).** A process of the same user, a sibling agent included, that reads an agent's
  `NIKA_HOOK_TOKEN` can post hooks as that agent. It can change the agent's status (a forged `SessionEnd` also makes a
  later failed exit read as Ended), or take its one hold, so that the agent's real request is answered `{}` at once and
  Claude asks by itself. Nothing is approved. Accepted: the single-user trust model; spec 3.7 defines H1 with this
  token, and a release decides nothing (`{}`). Spec 3.4 point 6 draws the opposite rule for what a token may decide:
  tokens are readable by every same-user process, so nothing relies on a token alone (and any local user can reach the
  port). What would close it: a transport that shows the sender's process, as H2 does, with the port no longer taking
  the hook token. Test: none.
- **Windows, `SO_EXCLUSIVEADDRUSE`.** The H1 listener is bound without it. A process of the same user could bind the
  same port beside it and receive hooks, which carry the agent's hook token. Accepted under the trust model. Test: none.
- **How much is read before the token is checked.** The head, at most 8 KiB, read in chunks of 1 KiB, so up to about
  1 KiB of the body can arrive with it (the 8 KiB bound: `neg_h1_33_headers_or_more_than_8_kib_of_headers_is_431`; the
  1 KiB prefix: none). The body is read only after the token passes. After a refusal the host reads and
  drops at most 64 KiB, for at most 100 ms, so the answer is not lost to a reset. Test of the refusal without waiting for
  the body: `neg_h1_an_unknown_token_is_refused_at_once_without_waiting_for_the_body`; of the 64 KiB and 100 ms: none.

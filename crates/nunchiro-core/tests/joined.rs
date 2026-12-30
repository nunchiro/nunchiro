#![allow(clippy::duplicate_mod)]

#[path = "account_check_churn.rs"]
mod account_check_churn;
#[path = "account_codex_reset.rs"]
mod account_codex_reset;
#[path = "account_limit.rs"]
mod account_limit;
#[path = "account_remove.rs"]
mod account_remove;
#[path = "account_session.rs"]
mod account_session;
#[path = "accounts.rs"]
mod accounts;
#[path = "acp.rs"]
mod acp;
#[path = "acp_setup.rs"]
mod acp_setup;
#[path = "acp_steer.rs"]
mod acp_steer;
#[path = "activity_exit.rs"]
mod activity_exit;
#[path = "agent_ended_race.rs"]
mod agent_ended_race;
#[path = "agent_exit_shell.rs"]
mod agent_exit_shell;
#[path = "agent_update.rs"]
mod agent_update;
#[path = "artifact_detect.rs"]
mod artifact_detect;
#[path = "board_core.rs"]
mod board_core;
#[path = "board_model.rs"]
mod board_model;
#[path = "board_nudge.rs"]
mod board_nudge;
#[path = "board_queue.rs"]
mod board_queue;
#[path = "board_rights.rs"]
mod board_rights;
#[path = "board_settings.rs"]
mod board_settings;
#[path = "board_sources.rs"]
mod board_sources;
#[path = "board_sources_transport.rs"]
mod board_sources_transport;
#[path = "board_transport.rs"]
mod board_transport;
#[path = "board_write.rs"]
mod board_write;
#[path = "bot_faces.rs"]
mod bot_faces;
#[path = "bot_memory.rs"]
mod bot_memory;
#[path = "browser_verbs.rs"]
mod browser_verbs;
#[path = "cf5_side_chat.rs"]
mod cf5_side_chat;
#[path = "chat_api.rs"]
mod chat_api;
#[path = "chat_http.rs"]
mod chat_http;
#[path = "chat_projection.rs"]
mod chat_projection;
#[path = "chat_stop_keys.rs"]
mod chat_stop_keys;
#[path = "chat_store.rs"]
mod chat_store;
#[path = "chat_turn_files.rs"]
mod chat_turn_files;
#[path = "claude_limits.rs"]
mod claude_limits;
#[path = "close_undo.rs"]
mod close_undo;
#[path = "close_undo_followups.rs"]
mod close_undo_followups;
#[path = "codex_conversation.rs"]
mod codex_conversation;
#[path = "coordinator.rs"]
mod coordinator;
#[path = "decision_answers.rs"]
mod decision_answers;
#[path = "diff_core.rs"]
mod diff_core;
#[path = "diff_session.rs"]
mod diff_session;
#[path = "exit_lock.rs"]
mod exit_lock;
#[path = "files_api.rs"]
mod files_api;
#[path = "first_run_detect.rs"]
mod first_run_detect;
#[path = "folders.rs"]
mod folders;
#[path = "git_write.rs"]
mod git_write;
#[path = "handoff.rs"]
mod handoff;
#[path = "hands.rs"]
mod hands;
#[path = "hands_read_and_class.rs"]
mod hands_read_and_class;
#[path = "home_view.rs"]
mod home_view;
#[path = "http_auth.rs"]
mod http_auth;
#[path = "http_frame_reply.rs"]
mod http_frame_reply;
#[path = "http_job_churn.rs"]
mod http_job_churn;
#[path = "images_put.rs"]
mod images_put;
#[path = "ledger.rs"]
mod ledger;
#[path = "libs.rs"]
mod libs;
#[path = "login_path.rs"]
mod login_path;
#[path = "memory_search.rs"]
mod memory_search;
#[path = "opener_in_process.rs"]
mod opener_in_process;
#[path = "orchestration_caps.rs"]
mod orchestration_caps;
#[path = "outbox.rs"]
mod outbox;
#[path = "owner_boundary.rs"]
mod owner_boundary;
#[path = "perm_chip.rs"]
mod perm_chip;
#[path = "picker_switch.rs"]
mod picker_switch;
#[path = "plugin_access.rs"]
mod plugin_access;
#[path = "plugins_online.rs"]
mod plugins_online;
#[path = "pr_chip.rs"]
mod pr_chip;
#[path = "pr_live.rs"]
mod pr_live;
#[path = "problems.rs"]
mod problems;
#[path = "projects_gates.rs"]
mod projects_gates;
#[path = "queue_journal.rs"]
mod queue_journal;
#[path = "queue_persistence.rs"]
mod queue_persistence;
#[path = "remote_chat.rs"]
mod remote_chat;
#[path = "sandbox_limits.rs"]
mod sandbox_limits;
#[path = "sandbox_runner.rs"]
mod sandbox_runner;
#[path = "schedule.rs"]
mod schedule;
#[path = "scrollback_edit.rs"]
mod scrollback_edit;
#[path = "scrollback_mask.rs"]
mod scrollback_mask;
#[path = "scrollback_watch.rs"]
mod scrollback_watch;
#[path = "send_command.rs"]
mod send_command;
#[path = "session_close_card.rs"]
mod session_close_card;
#[path = "session_context.rs"]
mod session_context;
#[path = "settings_feature_cap.rs"]
mod settings_feature_cap;
#[path = "skill_launch.rs"]
mod skill_launch;
#[path = "skill_text.rs"]
mod skill_text;
#[path = "socket_path.rs"]
mod socket_path;
#[path = "stale_decision.rs"]
mod stale_decision;
#[path = "subagents.rs"]
mod subagents;
#[path = "switch.rs"]
mod switch;
#[path = "task_after.rs"]
mod task_after;
#[path = "task_after_rules.rs"]
mod task_after_rules;
#[path = "themes_online.rs"]
mod themes_online;
#[path = "tree_store.rs"]
mod tree_store;
#[path = "turn_memory.rs"]
mod turn_memory;
#[path = "usage.rs"]
mod usage;
#[path = "user_commands.rs"]
mod user_commands;
#[path = "user_env.rs"]
mod user_env;
#[path = "version_probe.rs"]
mod version_probe;
#[path = "version_probe_restart.rs"]
mod version_probe_restart;
#[path = "waiting_core.rs"]
mod waiting_core;
#[path = "waiting_sources.rs"]
mod waiting_sources;
#[path = "widgets_run.rs"]
mod widgets_run;
#[path = "widgets_transport.rs"]
mod widgets_transport;
#[path = "window_clocks.rs"]
mod window_clocks;
#[path = "work_package.rs"]
mod work_package;
#[path = "worktree_ahead.rs"]
mod worktree_ahead;
#[path = "worktree_autoclean.rs"]
mod worktree_autoclean;
#[path = "worktree_branch_title.rs"]
mod worktree_branch_title;
#[path = "worktree_branches.rs"]
mod worktree_branches;
#[path = "worktree_facts.rs"]
mod worktree_facts;
#[path = "worktree_loss_rules.rs"]
mod worktree_loss_rules;
#[path = "worktree_merged_proof.rs"]
mod worktree_merged_proof;
#[path = "worktree_setup.rs"]
mod worktree_setup;
#[path = "worktree_shared.rs"]
mod worktree_shared;

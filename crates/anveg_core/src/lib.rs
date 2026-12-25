//! GUI-free core logic for Anveg Code.
//!
//! Nothing in this crate depends on GPUI. Everything here is unit-tested.

pub mod atomic;
pub mod chime;
pub mod claude_env;
pub mod command_icons;
pub mod commit_messages;
pub mod config;
pub mod debounce;
pub mod files;
pub mod fswatch;
pub mod gh;
pub mod git;
pub mod git_activity;
pub mod github_api;
pub mod github_auth;
pub mod op_log;
pub mod github_publish;
pub mod idle_report;
pub mod images;
pub mod launcher;
pub mod merge3;
pub mod notes;
pub mod path_tree;
pub mod paths;
pub mod plan_read;
pub mod procinfo;
pub mod process;
pub mod project_switcher;
pub mod recent_windows;
pub mod search;
pub mod session_index;
pub mod shell_command;
pub mod side_diff;
pub mod status;
pub mod time;
pub mod transcripts;
pub mod watcher;

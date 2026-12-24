//! Shared CLI and in-process operations for the native client. No UI dependencies.

pub mod agents;
pub mod codex;
pub mod collaboration;
pub mod formatter;
pub mod git;
mod process;
pub mod rollout;
pub mod search;

pub mod markdown;
mod transcript;

pub use transcript::{nw_terminal_estimate, nw_token_estimate, TerminalEstimate, TokenEstimate};
pub mod session_index;
pub mod work_summary;
mod worktree;
pub use worktree::branch;

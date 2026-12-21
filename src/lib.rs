//! Shared CLI and in-process operations for the native client. No UI dependencies.

pub mod git;
pub mod search;

pub mod markdown;
mod transcript;

pub use transcript::{nw_terminal_estimate, nw_token_estimate, TerminalEstimate, TokenEstimate};
mod session_index;
mod work_summary;
mod worktree;

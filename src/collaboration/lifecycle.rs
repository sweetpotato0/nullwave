//! Central lifecycle rules for collaboration entities.
//!
//! Store and worker code both need to answer the same question before they
//! write a state change.  Keeping the transition matrix here prevents the UI,
//! worker and persistence layer from gradually growing different ideas about
//! what a task or run can do.

use super::model::{ApprovalStatus, ArtifactStatus, MessageStatus, RunStatus, TaskStatus};

/// Returns whether a task may move from `from` to `to`.
///
/// Repeating a state is idempotent.  Cancellation is terminal and must be
/// represented by creating a new attempt or task instead of mutating history.
pub fn task_transition_allowed(from: TaskStatus, to: TaskStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        TaskStatus::Planning => matches!(
            to,
            TaskStatus::Collaborating | TaskStatus::Paused | TaskStatus::Cancelled
        ),
        TaskStatus::Collaborating => matches!(
            to,
            TaskStatus::WaitingUser
                | TaskStatus::Blocked
                | TaskStatus::Converging
                | TaskStatus::Paused
                | TaskStatus::Failed
                | TaskStatus::Cancelled
        ),
        TaskStatus::WaitingUser => matches!(
            to,
            TaskStatus::Collaborating
                | TaskStatus::Completed
                | TaskStatus::Paused
                | TaskStatus::Cancelled
        ),
        TaskStatus::Blocked => matches!(
            to,
            TaskStatus::Collaborating
                | TaskStatus::Paused
                | TaskStatus::Cancelled
                | TaskStatus::Failed
        ),
        TaskStatus::Converging => matches!(
            to,
            TaskStatus::Collaborating
                | TaskStatus::WaitingUser
                | TaskStatus::Completed
                | TaskStatus::Paused
                | TaskStatus::Failed
                | TaskStatus::Cancelled
        ),
        TaskStatus::Completed => matches!(to, TaskStatus::Collaborating),
        TaskStatus::Paused => matches!(
            to,
            TaskStatus::Planning | TaskStatus::Collaborating | TaskStatus::Cancelled
        ),
        TaskStatus::Failed => matches!(
            to,
            TaskStatus::Planning | TaskStatus::Collaborating | TaskStatus::Cancelled
        ),
        TaskStatus::Cancelled => false,
    }
}

/// Returns whether a run may move from `from` to `to`.
pub fn run_transition_allowed(from: RunStatus, to: RunStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        RunStatus::Queued => matches!(
            to,
            RunStatus::Running
                | RunStatus::Waiting
                | RunStatus::Blocked
                | RunStatus::Cancelled
                | RunStatus::Interrupted
        ),
        RunStatus::Running => matches!(
            to,
            RunStatus::Waiting
                | RunStatus::Blocked
                | RunStatus::Completed
                | RunStatus::Failed
                | RunStatus::Cancelled
                | RunStatus::Interrupted
        ),
        RunStatus::Waiting => matches!(
            to,
            RunStatus::Running
                | RunStatus::Blocked
                | RunStatus::Completed
                | RunStatus::Failed
                | RunStatus::Cancelled
                | RunStatus::Interrupted
        ),
        RunStatus::Blocked => matches!(
            to,
            RunStatus::Running
                | RunStatus::Waiting
                | RunStatus::Failed
                | RunStatus::Cancelled
                | RunStatus::Interrupted
        ),
        RunStatus::Completed | RunStatus::Cancelled => false,
        RunStatus::Failed | RunStatus::Interrupted => {
            matches!(to, RunStatus::Queued | RunStatus::Cancelled)
        }
    }
}

/// Returns whether an incoming message state is a valid monotonic update.
pub fn message_transition_allowed(from: MessageStatus, to: MessageStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        MessageStatus::Open => matches!(
            to,
            MessageStatus::InProgress
                | MessageStatus::Responded
                | MessageStatus::Closed
                | MessageStatus::Invalidated
        ),
        MessageStatus::InProgress => matches!(
            to,
            MessageStatus::Responded | MessageStatus::Closed | MessageStatus::Invalidated
        ),
        MessageStatus::Responded => {
            matches!(to, MessageStatus::Closed | MessageStatus::Invalidated)
        }
        MessageStatus::Closed | MessageStatus::Invalidated => false,
    }
}

/// Returns whether an artifact review can advance the current artifact.
pub fn artifact_transition_allowed(from: ArtifactStatus, to: ArtifactStatus) -> bool {
    if from == to {
        return true;
    }
    match from {
        ArtifactStatus::Draft => {
            matches!(to, ArtifactStatus::PendingReview | ArtifactStatus::Archived)
        }
        ArtifactStatus::PendingReview => matches!(
            to,
            ArtifactStatus::Accepted
                | ArtifactStatus::ConditionallyAccepted
                | ArtifactStatus::ChangesRequested
                | ArtifactStatus::Rejected
                | ArtifactStatus::Indeterminate
                | ArtifactStatus::Archived
        ),
        ArtifactStatus::ChangesRequested => {
            matches!(to, ArtifactStatus::PendingReview | ArtifactStatus::Archived)
        }
        ArtifactStatus::Accepted | ArtifactStatus::ConditionallyAccepted => {
            matches!(to, ArtifactStatus::Superseded | ArtifactStatus::Archived)
        }
        ArtifactStatus::Rejected | ArtifactStatus::Indeterminate => {
            matches!(to, ArtifactStatus::PendingReview | ArtifactStatus::Archived)
        }
        ArtifactStatus::Superseded | ArtifactStatus::Archived => false,
    }
}

/// Returns whether an approval can be resolved from its current state.
pub fn approval_transition_allowed(from: ApprovalStatus, to: ApprovalStatus) -> bool {
    if from == to {
        return true;
    }
    matches!(from, ApprovalStatus::Pending)
        && matches!(
            to,
            ApprovalStatus::Approved
                | ApprovalStatus::Rejected
                | ApprovalStatus::NeedsInformation
                | ApprovalStatus::Cancelled
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_matrix_keeps_terminal_cancelled_state() {
        assert!(task_transition_allowed(
            TaskStatus::Planning,
            TaskStatus::Collaborating
        ));
        assert!(task_transition_allowed(
            TaskStatus::Failed,
            TaskStatus::Collaborating
        ));
        assert!(!task_transition_allowed(
            TaskStatus::Cancelled,
            TaskStatus::Collaborating
        ));
        assert!(task_transition_allowed(
            TaskStatus::Collaborating,
            TaskStatus::Collaborating
        ));
    }

    #[test]
    fn run_matrix_allows_retry_only_after_a_finished_attempt() {
        assert!(run_transition_allowed(
            RunStatus::Queued,
            RunStatus::Running
        ));
        assert!(run_transition_allowed(RunStatus::Failed, RunStatus::Queued));
        assert!(!run_transition_allowed(
            RunStatus::Running,
            RunStatus::Queued
        ));
        assert!(!run_transition_allowed(
            RunStatus::Completed,
            RunStatus::Running
        ));
    }

    #[test]
    fn message_and_artifact_reviews_are_monotonic() {
        assert!(message_transition_allowed(
            MessageStatus::Open,
            MessageStatus::InProgress
        ));
        assert!(!message_transition_allowed(
            MessageStatus::Closed,
            MessageStatus::Open
        ));
        assert!(artifact_transition_allowed(
            ArtifactStatus::PendingReview,
            ArtifactStatus::Accepted
        ));
        assert!(artifact_transition_allowed(
            ArtifactStatus::Accepted,
            ArtifactStatus::Superseded
        ));
        assert!(!artifact_transition_allowed(
            ArtifactStatus::Archived,
            ArtifactStatus::PendingReview
        ));
    }

    #[test]
    fn approval_can_only_be_resolved_once() {
        assert!(approval_transition_allowed(
            ApprovalStatus::Pending,
            ApprovalStatus::Approved
        ));
        assert!(!approval_transition_allowed(
            ApprovalStatus::Approved,
            ApprovalStatus::Rejected
        ));
    }
}

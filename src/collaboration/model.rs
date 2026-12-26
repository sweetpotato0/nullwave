use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

pub const SCHEMA_VERSION: u32 = 1;

pub fn new_id(prefix: &str) -> String {
    format!("{}-{}", prefix, Uuid::new_v4())
}

pub fn now_string() -> String {
    // RFC3339-like UTC timestamps sort lexicographically and do not require a
    // time crate in the core process.
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{}Z", seconds)
}

macro_rules! string_enum {
    ($name:ident { $($variant:ident => $value:literal),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }
        impl $name {
            pub fn as_str(&self) -> &'static str { match self { $(Self::$variant => $value),+ } }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str(self.as_str()) }
        }
        impl FromStr for $name {
            type Err = String;
            fn from_str(value: &str) -> Result<Self, Self::Err> {
                match value { $($value => Ok(Self::$variant),)+ _ => Err(format!("unknown {}: {}", stringify!($name), value)) }
            }
        }
    };
}

string_enum!(TaskKind {
    Formal => "formal",
    Exploration => "exploration"
});

string_enum!(TaskStatus {
    Planning => "planning",
    Collaborating => "collaborating",
    WaitingUser => "waiting_user",
    Blocked => "blocked",
    Converging => "converging",
    Completed => "completed",
    Paused => "paused",
    Failed => "failed",
    Cancelled => "cancelled"
});

string_enum!(RelationType {
    DependsOn => "depends_on",
    ProvidesInformation => "provides_information",
    RequestsReview => "requests_review",
    Challenges => "challenges",
    Blocks => "blocks",
    Handoff => "handoff",
    Supersedes => "supersedes",
    Reopens => "reopens",
    Merges => "merges"
});

string_enum!(MessageType {
    Request => "request",
    Proposal => "proposal",
    Review => "review",
    Challenge => "challenge",
    Blocker => "blocker",
    Handoff => "handoff",
    Progress => "progress",
    Decision => "decision",
    Evidence => "evidence",
    Completion => "completion"
});

string_enum!(MessageStatus {
    Open => "open",
    InProgress => "in_progress",
    Responded => "responded",
    Closed => "closed",
    Invalidated => "invalidated"
});

string_enum!(ArtifactType {
    Requirement => "requirement",
    Architecture => "architecture",
    CodeChange => "code_change",
    TestReport => "test_report",
    SecurityReport => "security_report",
    Research => "research",
    Release => "release",
    Retrospective => "retrospective",
    Generic => "generic"
});

string_enum!(ArtifactStatus {
    Draft => "draft",
    PendingReview => "pending_review",
    Accepted => "accepted",
    ConditionallyAccepted => "conditionally_accepted",
    ChangesRequested => "changes_requested",
    Rejected => "rejected",
    Indeterminate => "indeterminate",
    Superseded => "superseded",
    Archived => "archived"
});

string_enum!(ReviewResult {
    Accepted => "accepted",
    ConditionallyAccepted => "conditionally_accepted",
    ChangesRequested => "changes_requested",
    Rejected => "rejected",
    Indeterminate => "indeterminate"
});

string_enum!(ApprovalKind {
    FileWrite => "file_write",
    Command => "command",
    Network => "network",
    Credential => "credential",
    ExternalChannel => "external_channel",
    Publish => "publish",
    Delete => "delete",
    Budget => "budget",
    Conflict => "conflict",
    FinalConfirmation => "final_confirmation",
    Other => "other"
});

string_enum!(ApprovalStatus {
    Pending => "pending",
    Approved => "approved",
    Rejected => "rejected",
    NeedsInformation => "needs_information",
    Cancelled => "cancelled"
});

string_enum!(RunStatus {
    Queued => "queued",
    Running => "running",
    Waiting => "waiting",
    Blocked => "blocked",
    Completed => "completed",
    Failed => "failed",
    Cancelled => "cancelled",
    Interrupted => "interrupted"
});

string_enum!(ActorKind {
    User => "user",
    Agent => "agent",
    System => "system"
});

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub workspace_id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub objective: String,
    pub kind: TaskKind,
    pub status: TaskStatus,
    pub owner_agent_id: Option<String>,
    pub success_conditions: Vec<String>,
    pub required_artifacts: Vec<String>,
    pub risk_level: String,
    pub auto_complete_allowed: bool,
    pub workspace_mode: String,
    pub worktree_enabled: bool,
    pub worktree_path: Option<String>,
    pub revision: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    pub id: String,
    pub workspace_id: String,
    pub scope_task_id: Option<String>,
    pub role: String,
    pub name: String,
    pub capability: String,
    pub status: String,
    pub policy_json: serde_json::Value,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentTemplate {
    pub id: String,
    pub workspace_id: String,
    pub role: String,
    pub name: String,
    pub capability: String,
    pub model: Option<String>,
    pub is_builtin: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskAgentProfile {
    pub workspace_id: String,
    pub task_id: String,
    pub agent_id: String,
    pub role: String,
    pub name: String,
    pub capability: String,
    pub model: Option<String>,
    pub template_id: Option<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: String,
    pub workspace_id: String,
    pub task_id: String,
    pub reply_to_id: Option<String>,
    pub sender_id: String,
    pub recipient_id: Option<String>,
    pub message_type: MessageType,
    pub status: MessageStatus,
    pub content: String,
    pub expected_action: Option<String>,
    pub priority: String,
    pub due_at: Option<String>,
    pub evidence_json: serde_json::Value,
    pub session_thread_id: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub workspace_id: String,
    pub task_id: String,
    pub producer_id: String,
    pub artifact_type: ArtifactType,
    pub title: String,
    pub status: ArtifactStatus,
    pub required: bool,
    pub latest_version: i64,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactVersion {
    pub id: String,
    pub artifact_id: String,
    pub version: i64,
    pub content: String,
    pub content_ref: Option<String>,
    pub evidence_json: serde_json::Value,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub id: String,
    pub artifact_id: String,
    pub version: i64,
    pub reviewer_id: String,
    pub result: ReviewResult,
    pub comment: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub workspace_id: String,
    pub task_id: Option<String>,
    pub run_id: Option<String>,
    pub kind: ApprovalKind,
    pub status: ApprovalStatus,
    pub title: String,
    pub detail: String,
    pub requested_by: String,
    pub resolved_by: Option<String>,
    pub response: Option<String>,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub workspace_id: String,
    pub task_id: String,
    pub agent_id: String,
    pub status: RunStatus,
    pub input_json: serde_json::Value,
    pub output_json: serde_json::Value,
    pub attempt: i64,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub workspace_id: String,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub agent_id: Option<String>,
    pub values: serde_json::Value,
    pub revision: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProposal {
    pub id: String,
    pub workspace_id: String,
    pub proposer_id: String,
    pub content: String,
    pub scope: String,
    pub status: String,
    pub source_json: serde_json::Value,
    pub created_at: String,
    pub resolved_at: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub workspace_id: String,
    pub object_type: String,
    pub object_id: String,
    pub actor_kind: ActorKind,
    pub actor_id: String,
    pub event_type: String,
    pub payload: serde_json::Value,
    pub reason: Option<String>,
    pub revision: i64,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub workspace_id: String,
    pub task_id: Option<String>,
    pub run_id: Option<String>,
    pub metric: String,
    pub amount: f64,
    pub unit: String,
    pub source: String,
    pub exact: bool,
    #[serde(default)]
    pub idempotency_key: Option<String>,
    pub created_at: String,
}

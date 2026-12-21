use super::model::Event;
use super::store::{CollaborationStore, StoreResult};
use serde_json::{json, Value};

pub fn agent_summary(
    store: &CollaborationStore,
    workspace_id: &str,
    agent_id: Option<&str>,
) -> StoreResult<Value> {
    let events = super::event_log::page(store, workspace_id, 0, 5000, None)?;
    let filtered: Vec<&Event> = events
        .iter()
        .filter(|event| agent_id.map(|id| event.actor_id == id).unwrap_or(true))
        .collect();
    let completed = filtered
        .iter()
        .filter(|event| {
            event.event_type == "run.transitioned" && event.payload["status"] == "completed"
        })
        .count();
    let failed = filtered
        .iter()
        .filter(|event| {
            event.event_type == "run.transitioned" && event.payload["status"] == "failed"
        })
        .count();
    Ok(json!({
        "agentId": agent_id,
        "eventCount": filtered.len(),
        "completedRuns": completed,
        "failedRuns": failed,
        "successRate": if completed + failed == 0 { Value::Null } else { json!(completed as f64 / (completed + failed) as f64) },
        "source": "collaboration event log"
    }))
}

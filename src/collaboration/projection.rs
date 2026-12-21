use super::model::Event;
use super::store::{CollaborationStore, StoreResult};
use serde_json::{json, Value};

pub fn timeline(
    store: &CollaborationStore,
    workspace_id: &str,
    after_revision: i64,
    limit: usize,
) -> StoreResult<Value> {
    let limit = limit.clamp(1, 4999);
    let mut events = super::event_log::page(store, workspace_id, after_revision, limit + 1, None)?;
    let has_more = events.len() > limit;
    events.truncate(limit);
    let next_revision = events
        .last()
        .map(|event| event.revision)
        .unwrap_or(after_revision);
    Ok(json!({
        "events": events,
        "afterRevision": after_revision,
        "nextRevision": next_revision,
        "hasMore": has_more
    }))
}

pub fn replay(events: &[Event]) -> Value {
    let mut initial_state = None;
    let mut projected_state = None;
    let mut transitions = Vec::new();
    let mut timeline = Vec::with_capacity(events.len());
    for event in events {
        match event.event_type.as_str() {
            "task.created" => {
                let created = event.payload.get("task").cloned();
                if initial_state.is_none() {
                    initial_state = created.clone();
                }
                projected_state = created;
            }
            "task.transitioned" => {
                let transition = json!({
                    "revision": event.revision,
                    "from": event.payload.get("from"),
                    "to": event.payload.get("to"),
                    "actorId": event.actor_id,
                    "createdAt": event.created_at,
                    "reason": event.reason
                });
                transitions.push(transition);
                if let Some(state) = projected_state.as_mut().and_then(Value::as_object_mut) {
                    if let Some(status) = event.payload.get("to") {
                        state.insert("status".into(), status.clone());
                    }
                    if let Some(revision) = state.get("revision").and_then(Value::as_i64) {
                        state.insert("revision".into(), json!(revision + 1));
                    }
                }
            }
            "task.worktree_bound" => {
                if let Some(state) = projected_state.as_mut().and_then(Value::as_object_mut) {
                    state.insert(
                        "worktreePath".into(),
                        event.payload.get("path").cloned().unwrap_or(Value::Null),
                    );
                    if let Some(revision) = state.get("revision").and_then(Value::as_i64) {
                        state.insert("revision".into(), json!(revision + 1));
                    }
                }
            }
            "task.worktree_cleared" => {
                if let Some(state) = projected_state.as_mut().and_then(Value::as_object_mut) {
                    state.insert("worktreePath".into(), Value::Null);
                    if let Some(revision) = state.get("revision").and_then(Value::as_i64) {
                        state.insert("revision".into(), json!(revision + 1));
                    }
                }
            }
            _ => {}
        }
        timeline.push(json!({
            "id": event.id,
            "revision": event.revision,
            "type": event.event_type,
            "actorId": event.actor_id,
            "payload": event.payload,
            "reason": event.reason,
            "createdAt": event.created_at
        }));
    }
    json!({
        "eventCount": events.len(),
        "initialState": initial_state,
        "projectedState": projected_state,
        "transitions": transitions,
        "events": timeline
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collaboration::{
        model::{ActorKind, TaskKind, TaskStatus},
        store::{CollaborationStore, TaskCreateInput, TaskTransitionInput},
    };

    fn event(revision: i64, event_type: &str, payload: Value) -> Event {
        Event {
            id: format!("event-{revision}"),
            workspace_id: "workspace".into(),
            object_type: "task".into(),
            object_id: "task-1".into(),
            actor_kind: ActorKind::Agent,
            actor_id: "developer".into(),
            event_type: event_type.into(),
            payload,
            reason: None,
            revision,
            created_at: format!("{revision}Z"),
        }
    }

    #[test]
    fn replay_projects_task_state_and_keeps_ordered_evidence() {
        let replayed = replay(&[
            event(
                1,
                "task.created",
                json!({"task": {"id":"task-1","status":"planning","revision":0,"worktreePath":null}}),
            ),
            event(
                2,
                "task.transitioned",
                json!({"from":"planning","to":"collaborating"}),
            ),
            event(3, "task.worktree_bound", json!({"path":"/tmp/task-1"})),
        ]);

        assert_eq!(replayed["projectedState"]["status"], "collaborating");
        assert_eq!(replayed["projectedState"]["revision"], 2);
        assert_eq!(replayed["projectedState"]["worktreePath"], "/tmp/task-1");
        assert_eq!(replayed["transitions"].as_array().unwrap().len(), 1);
        assert_eq!(replayed["events"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn timeline_cursor_reports_more_only_when_an_extra_event_exists() {
        let mut store = CollaborationStore::in_memory().unwrap();
        let workspace_id = store
            .ensure_workspace("/tmp/projection-timeline", Some("workspace-projection"))
            .unwrap();
        let task = store
            .create_task(TaskCreateInput {
                workspace_id: workspace_id.clone(),
                parent_id: None,
                title: "Timeline task".into(),
                objective: "Check cursor semantics".into(),
                kind: TaskKind::Exploration,
                owner_agent_id: None,
                success_conditions: Vec::new(),
                required_artifacts: Vec::new(),
                risk_level: "normal".into(),
                auto_complete_allowed: false,
                workspace_mode: "shared_write".into(),
                worktree_enabled: false,
                actor_id: "user".into(),
            })
            .unwrap();
        let first = timeline(&store, &workspace_id, 0, 1).unwrap();
        assert_eq!(first["hasMore"], false);

        let task = store
            .transition_task(TaskTransitionInput {
                task_id: task.id,
                status: TaskStatus::Collaborating,
                expected_revision: Some(task.revision),
                actor_id: "user".into(),
                reason: None,
            })
            .unwrap();
        let first = timeline(&store, &workspace_id, 0, 1).unwrap();
        assert_eq!(first["hasMore"], true);
        let next_revision = first["nextRevision"].as_i64().unwrap();
        let second = timeline(&store, &workspace_id, next_revision, 1).unwrap();
        assert_eq!(second["hasMore"], false);
        assert_eq!(second["events"][0]["revision"], 2);
        assert_eq!(task.status, TaskStatus::Collaborating);
    }
}

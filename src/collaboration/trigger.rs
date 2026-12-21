use super::store::{CollaborationStore, StoreError, StoreResult};
use serde_json::{json, Value};

pub fn upsert(
    store: &mut CollaborationStore,
    workspace_id: &str,
    trigger_type: &str,
    config: Value,
    enabled: bool,
    actor_id: &str,
) -> StoreResult<Value> {
    if trigger_type.trim().is_empty() {
        return Err(StoreError::Invalid("triggerType is required".into()));
    }
    let id = format!("trigger-{}", uuid::Uuid::new_v4());
    store.upsert_trigger(
        workspace_id,
        &id,
        trigger_type,
        &config,
        enabled,
        &super::model::now_string(),
        actor_id,
    )?;
    Ok(json!({"id": id, "triggerType": trigger_type, "config": config, "enabled": enabled}))
}

pub fn list(store: &CollaborationStore, workspace_id: &str) -> StoreResult<Vec<Value>> {
    store.list_triggers(workspace_id)
}

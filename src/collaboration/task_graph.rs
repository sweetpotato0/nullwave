use super::model::{RelationType, Task};
use super::store::{
    CollaborationStore, RelationInput, StoreError, StoreResult, TaskCreateInput,
    TaskTransitionInput,
};
use serde_json::{json, Value};

pub fn create_task(store: &mut CollaborationStore, input: TaskCreateInput) -> StoreResult<Task> {
    store.create_task(input)
}
pub fn transition(store: &mut CollaborationStore, input: TaskTransitionInput) -> StoreResult<Task> {
    store.transition_task(input)
}
pub fn add_relation(store: &mut CollaborationStore, input: RelationInput) -> StoreResult<Value> {
    store.add_relation(input)
}

pub fn ready_tasks(
    store: &CollaborationStore,
    workspace_id: &str,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<Value>> {
    Ok(store
        .ready_tasks(workspace_id, limit, offset)?
        .into_iter()
        .map(|task| json!(task))
        .collect())
}

pub fn ready_tasks_page(
    store: &CollaborationStore,
    workspace_id: &str,
    limit: usize,
    after: Option<(&str, &str)>,
) -> StoreResult<(Vec<Task>, bool)> {
    store.ready_tasks_after(workspace_id, limit, after)
}

pub fn graph_page(
    store: &CollaborationStore,
    workspace_id: &str,
    offset: usize,
    limit: usize,
) -> StoreResult<Value> {
    let tasks = store.list_tasks(workspace_id, None, limit, offset)?;
    let relations = store.relations(workspace_id, None)?;
    Ok(json!({"tasks": tasks, "relations": relations, "offset": offset, "limit": limit.min(5000)}))
}

pub fn validate_relation_type(value: &str) -> StoreResult<RelationType> {
    value.parse().map_err(StoreError::Invalid)
}

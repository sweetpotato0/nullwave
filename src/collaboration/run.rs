use super::model::{Run, RunStatus};
use super::store::{CollaborationStore, StoreResult};
use serde_json::Value;

pub fn start(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    agent_id: &str,
    input: Value,
    actor_id: &str,
    request_limit: Option<f64>,
    concurrency_limit: Option<f64>,
) -> StoreResult<Option<Run>> {
    store.start_run_with_limits(
        workspace_id,
        task_id,
        agent_id,
        input,
        actor_id,
        request_limit,
        concurrency_limit,
    )
}

pub fn transition(
    store: &mut CollaborationStore,
    workspace_id: &str,
    run_id: &str,
    status: RunStatus,
    output: Option<Value>,
    actor_id: &str,
    reason: Option<&str>,
) -> StoreResult<Value> {
    store.transition_run(workspace_id, run_id, status, output, actor_id, reason)
}

use super::store::{CollaborationStore, StoreResult};
use serde_json::{json, Value};

/// Returns work that is ready without imposing a product-level concurrency
/// cap.  An adapter can consume the rows according to the user's policy and
/// the machine's actual backpressure.
pub fn tick(
    store: &CollaborationStore,
    workspace_id: &str,
    limit: usize,
    after: Option<(&str, &str)>,
) -> StoreResult<Value> {
    let (ready, has_more) = super::task_graph::ready_tasks_page(store, workspace_id, limit, after)?;
    let next_cursor = ready
        .last()
        .map(|task| json!({"createdAt": task.created_at, "taskId": task.id}));
    Ok(json!({
        "ready": ready,
        "count": ready.len(),
        "hasMore": has_more,
        "nextCursor": next_cursor,
        "backpressure": "delegated_to_runtime",
        "reason": "依赖已满足，等待 Agent adapter 调度"
    }))
}

use super::model::{ArtifactType, ReviewResult};
use super::store::{CollaborationStore, StoreResult};
use serde_json::Value;

pub fn submit(
    store: &mut CollaborationStore,
    workspace_id: &str,
    task_id: &str,
    producer_id: &str,
    artifact_type: ArtifactType,
    title: &str,
    content: &str,
    required: bool,
    evidence: Value,
) -> StoreResult<Value> {
    store.submit_artifact(
        workspace_id,
        task_id,
        producer_id,
        artifact_type,
        title,
        content,
        required,
        evidence,
    )
}

pub fn review(
    store: &mut CollaborationStore,
    workspace_id: &str,
    artifact_id: &str,
    reviewer_id: &str,
    version: i64,
    result: ReviewResult,
    comment: &str,
) -> StoreResult<Value> {
    store.review_artifact(
        workspace_id,
        artifact_id,
        reviewer_id,
        version,
        result,
        comment,
    )
}

pub fn required_artifacts_complete(
    store: &CollaborationStore,
    workspace_id: &str,
    task_id: &str,
) -> StoreResult<bool> {
    let artifacts = store.artifacts(workspace_id, Some(task_id))?;
    Ok(!artifacts.is_empty()
        && artifacts
            .iter()
            .filter(|artifact| artifact["required"].as_bool().unwrap_or(false))
            .all(|artifact| {
                matches!(
                    artifact["status"].as_str(),
                    Some("accepted" | "conditionally_accepted")
                )
            }))
}

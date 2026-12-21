use super::store::{CollaborationStore, StoreResult};
use serde_json::Value;

pub fn propose(
    store: &mut CollaborationStore,
    workspace_id: &str,
    proposer_id: &str,
    content: &str,
    scope: &str,
    source: Value,
) -> StoreResult<super::model::MemoryProposal> {
    store.propose_memory(workspace_id, proposer_id, content, scope, source)
}

pub fn resolve(
    store: &mut CollaborationStore,
    workspace_id: &str,
    proposal_id: &str,
    status: &str,
    actor_id: &str,
) -> StoreResult<Value> {
    store.resolve_memory(workspace_id, proposal_id, status, actor_id)
}

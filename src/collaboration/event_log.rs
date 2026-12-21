use super::model::Event;
use super::store::{CollaborationStore, StoreResult};
pub fn page(
    store: &CollaborationStore,
    workspace_id: &str,
    after_revision: i64,
    limit: usize,
    object_id: Option<&str>,
) -> StoreResult<Vec<Event>> {
    let mut events = store.list_events(workspace_id, after_revision, limit, object_id)?;
    for event in &mut events {
        event.workspace_id = workspace_id.to_owned();
    }
    Ok(events)
}

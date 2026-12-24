//! Per-window index. Swift and GPUI share the same completion semantics. Streamed text
//! never enters this index. Only a changed workspace sends a slot snapshot.
use std::collections::HashMap;

#[repr(C)]
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Counts {
    pub total: usize,
    pub running: usize,
    pub attention: usize,
    pub failed: usize,
    pub unread: usize,
}

#[repr(C)]
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub id: [u8; 16],
    pub run: u64,
    pub running: bool,
    pub attention: bool,
    pub failed: bool,
    pub completed: bool,
    pub visible: bool,
}

#[derive(Default)]
struct Project {
    slots: HashMap<[u8; 16], (u64, bool, bool)>,
    counts: Counts,
}

#[derive(Default)]
pub struct Index {
    projects: HashMap<usize, Project>,
    counts: Counts,
}

impl Index {
    pub fn counts(&self) -> Counts {
        self.counts
    }

    pub fn is_unread(&self, key: usize, id: [u8; 16]) -> bool {
        self.projects
            .get(&key)
            .and_then(|p| p.slots.get(&id))
            .is_some_and(|entry| entry.2)
    }

    pub fn replace(&mut self, key: usize, slots: &[Slot]) {
        let old = self.projects.remove(&key).unwrap_or_default();
        self.counts.total -= old.counts.total;
        self.counts.running -= old.counts.running;
        self.counts.attention -= old.counts.attention;
        self.counts.failed -= old.counts.failed;
        self.counts.unread -= old.counts.unread;
        if slots.is_empty() {
            return;
        }
        let mut project = Project::default();
        project.slots.reserve(slots.len());
        for slot in slots {
            // The run counter also captures a whole turn completed between
            // two UI notifications. Do not announce already-restored history.
            let (run, running, unread) = old
                .slots
                .get(&slot.id)
                .copied()
                .unwrap_or((0, false, false));
            let unread = !slot.running
                && !slot.failed
                && !slot.attention
                && (unread || (running || slot.run > run) && slot.completed && !slot.visible);
            project
                .slots
                .insert(slot.id, (slot.run, slot.running, unread));
            project.counts.total += 1;
            project.counts.running += usize::from(slot.running);
            project.counts.attention += usize::from(slot.attention);
            project.counts.failed += usize::from(slot.failed);
            project.counts.unread += usize::from(unread);
        }
        self.counts.total += project.counts.total;
        self.counts.running += project.counts.running;
        self.counts.attention += project.counts.attention;
        self.counts.failed += project.counts.failed;
        self.counts.unread += project.counts.unread;
        self.projects.insert(key, project);
    }

    pub fn unread(&mut self, key: usize, id: [u8; 16], clear: bool) -> bool {
        let Some(project) = self.projects.get_mut(&key) else {
            return false;
        };
        let Some((_, _, unread)) = project.slots.get_mut(&id) else {
            return false;
        };
        let was_unread = *unread;
        if was_unread && clear {
            *unread = false;
            self.counts.unread -= 1;
            project.counts.unread -= 1;
        }
        was_unread
    }
}

#[no_mangle]
pub extern "C" fn nw_sessions_create() -> *mut Index {
    Box::into_raw(Box::<Index>::default())
}

/// # Safety
/// Each handle must be released exactly once after its last use.
#[no_mangle]
pub unsafe extern "C" fn nw_sessions_free(index: *mut Index) {
    if !index.is_null() {
        drop(unsafe { Box::from_raw(index) });
    }
}

/// # Safety
/// All operations on the live index are serialized. Slots are borrowed only
/// for the call. A null slots pointer with zero count removes this workspace.
#[no_mangle]
pub unsafe extern "C" fn nw_sessions_replace(
    index: &mut Index,
    key: usize,
    slots: *const Slot,
    count: usize,
) {
    if count == 0 {
        index.replace(key, &[]);
    } else if !slots.is_null() && count <= 250_000 {
        index.replace(key, unsafe { std::slice::from_raw_parts(slots, count) });
    }
}

#[no_mangle]
pub extern "C" fn nw_sessions_counts(index: &Index) -> Counts {
    index.counts
}

#[no_mangle]
pub extern "C" fn nw_sessions_unread(
    index: &mut Index,
    key: usize,
    id: &[u8; 16],
    clear: bool,
) -> bool {
    index.unread(key, *id, clear)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rapid_completion_seen_attention_and_archive_are_project_scoped() {
        let mut index = Index::default();
        let mut slot = Slot::default();
        index.replace(1, &[slot]);
        index.replace(2, &[slot]);
        slot.run += 1;
        slot.completed = true;
        index.replace(1, &[slot]);
        assert_eq!(index.counts.unread, 1);
        assert!(!index.unread(2, slot.id, false));
        assert!(index.unread(1, slot.id, true));
        index.replace(1, &[slot]);
        assert_eq!(index.counts.unread, 0);
        slot.attention = true;
        index.replace(2, &[slot]);
        assert_eq!(index.counts.attention, 1);
        index.replace(2, &[]);
        assert_eq!(
            index.counts,
            Counts {
                total: 1,
                ..Default::default()
            }
        );
        slot.run += 1;
        slot.attention = false;
        slot.visible = true;
        index.replace(1, &[slot]);
        assert_eq!(index.counts.unread, 0);
    }
}

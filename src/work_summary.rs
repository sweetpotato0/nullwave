//! A row feeds activity metadata in reverse order. No Swift message, image
//! or command output is retained, and names never need delimiter escaping.
use std::collections::HashSet;

#[derive(Default)]
pub struct Work {
    summary: Summary,
    targets: HashSet<(Vec<u8>, Vec<u8>)>,
    names: HashSet<(u32, Vec<u8>)>,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct Summary {
    active: usize,
    tools: usize,
    reads: usize,
    searches: usize,
    lists: usize,
    runs: usize,
    changes: [usize; 5],
    images: usize,
    web: usize,
    agents: usize,
    compact: usize,
    failed: bool,
    interrupted: bool,
}

// NWWorkKind in WorkbenchCore.h. A single set distinguishes names by category.
const TOOL: u32 = 0;
const READ: u32 = 1;
const SEARCH: u32 = 2;
const LIST: u32 = 3;
const RUN: u32 = 4;
const ADD: u32 = 5;
const MIXED: u32 = 9;
const IMAGE: u32 = 10;
const WEB: u32 = 11;
const AGENT: u32 = 12;
const COMPACT: u32 = 13;

impl Work {
    fn add(&mut self, kind: u32, name: &[u8], count: usize) {
        let unique = matches!(kind, TOOL | READ | ADD..=MIXED) || kind == AGENT && !name.is_empty();
        if unique && !self.names.insert((kind, name.to_owned())) {
            return;
        }
        let s = &mut self.summary;
        let value = match kind {
            TOOL => &mut s.tools,
            READ => &mut s.reads,
            SEARCH => &mut s.searches,
            LIST => &mut s.lists,
            RUN => &mut s.runs,
            ADD..=MIXED => &mut s.changes[(kind - ADD) as usize],
            IMAGE => &mut s.images,
            WEB => &mut s.web,
            AGENT => &mut s.agents,
            COMPACT => &mut s.compact,
            _ => return,
        };
        *value = value.saturating_add(count);
    }
}

#[no_mangle]
pub extern "C" fn nw_work_create() -> *mut Work {
    Box::into_raw(Box::<Work>::default())
}

/// # Safety
/// Consumes the handle returned by nw_work_create exactly once.
#[no_mangle]
pub unsafe extern "C" fn nw_work_finish(work: *mut Work) -> Summary {
    unsafe { Box::from_raw(work) }.summary
}

#[no_mangle]
pub extern "C" fn nw_work_message(
    work: &mut Work,
    index: usize,
    running: bool,
    failed: bool,
    interrupted: bool,
) -> bool {
    let s = &mut work.summary;
    let newest = running && s.active == 0;
    if newest {
        s.active = index.saturating_add(1);
    }
    s.failed |= failed;
    s.interrupted |= interrupted;
    newest
}

unsafe fn bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if data.is_null() || len > 1024 * 1024 {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(data, len) }
}

/// # Safety
/// Borrow the UTF-8 inputs synchronously. The newest entry for each distinct
/// (turn, target) determines activity and is the only one expanded in the row.
#[no_mangle]
pub unsafe extern "C" fn nw_work_target(
    work: &mut Work,
    turn: *const u8,
    len: usize,
    id: *const u8,
    size: usize,
) -> bool {
    work.targets
        .insert(unsafe { (bytes(turn, len).to_vec(), bytes(id, size).to_vec()) })
}

/// # Safety
/// Name is borrowed for this call. The tag is an NWWorkKind.
#[no_mangle]
pub unsafe extern "C" fn nw_work_add(
    work: &mut Work,
    kind: u32,
    name: *const u8,
    len: usize,
    count: usize,
) {
    work.add(kind, unsafe { bytes(name, len) }, count);
}

/// # Safety
/// The state string must be readable for len bytes.
#[no_mangle]
pub unsafe extern "C" fn nw_agent_active(data: *const u8, len: usize) -> bool {
    let value = unsafe { bytes(data, len) };
    [
        "started",
        "interacted",
        "running",
        "active",
        "inprogress",
        "in_progress",
    ]
    .iter()
    .any(|state| value.eq_ignore_ascii_case(state.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_are_per_operation_and_latest_agent_wins() {
        let mut work = Work::default();
        assert!(nw_work_message(&mut work, 3, true, false, false));
        assert!(!nw_work_message(&mut work, 2, true, false, false));
        assert_eq!(work.summary.active, 4);
        for kind in [READ, READ, ADD, MIXED, ADD, AGENT, AGENT] {
            work.add(kind, b"same", 1);
        }
        assert_eq!(work.summary.reads, 1);
        assert_eq!(work.summary.changes, [1, 0, 0, 0, 1]);
        assert_eq!(work.summary.agents, 1);
        let mut latest = |a: &[u8], b: &[u8]| unsafe {
            nw_work_target(&mut work, a.as_ptr(), a.len(), b.as_ptr(), b.len())
        };
        assert!(latest(b"turn\0", b"id"));
        assert!(latest(b"turn", b"\0id"));
        assert!(!latest(b"turn\0", b"id"));
    }
}

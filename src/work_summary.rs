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

/// Stable tags shared with NWWorkKind in WorkbenchCore.h, in display order.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Tool,
    Read,
    Search,
    List,
    Run,
    Added,
    Modified,
    Deleted,
    Renamed,
    Mixed,
    Image,
    Web,
    Agent,
    Compact,
}

impl Kind {
    pub const ALL: [Self; 14] = [
        Self::Tool,
        Self::Read,
        Self::Search,
        Self::List,
        Self::Run,
        Self::Added,
        Self::Modified,
        Self::Deleted,
        Self::Renamed,
        Self::Mixed,
        Self::Image,
        Self::Web,
        Self::Agent,
        Self::Compact,
    ];
}

impl Summary {
    fn field(&mut self, kind: Kind) -> &mut usize {
        match kind {
            Kind::Tool => &mut self.tools,
            Kind::Read => &mut self.reads,
            Kind::Search => &mut self.searches,
            Kind::List => &mut self.lists,
            Kind::Run => &mut self.runs,
            Kind::Added | Kind::Modified | Kind::Deleted | Kind::Renamed | Kind::Mixed => {
                &mut self.changes[kind as usize - Kind::Added as usize]
            }
            Kind::Image => &mut self.images,
            Kind::Web => &mut self.web,
            Kind::Agent => &mut self.agents,
            Kind::Compact => &mut self.compact,
        }
    }

    pub fn count(mut self, kind: Kind) -> usize {
        *self.field(kind)
    }
}

impl Work {
    pub fn summary(&self) -> Summary {
        self.summary
    }

    pub fn add(&mut self, kind: Kind, name: &[u8], count: usize) {
        let unique = matches!(
            kind,
            Kind::Tool
                | Kind::Read
                | Kind::Added
                | Kind::Modified
                | Kind::Deleted
                | Kind::Renamed
                | Kind::Mixed
        ) || kind == Kind::Agent && !name.is_empty();
        if unique && !self.names.insert((kind as u32, name.to_owned())) {
            return;
        }
        let value = self.summary.field(kind);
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
    if let Some(&tag) = Kind::ALL.get(kind as usize) {
        work.add(tag, unsafe { bytes(name, len) }, count);
    }
}

/// # Safety
/// The state string must be readable for len bytes.
#[no_mangle]
pub unsafe extern "C" fn nw_agent_active(data: *const u8, len: usize) -> bool {
    agent_active(unsafe { bytes(data, len) })
}

pub fn agent_active(value: &[u8]) -> bool {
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
    fn ffi_and_native_tags_agree() {
        let mut work = Work::default();
        for (i, &tag) in Kind::ALL.iter().enumerate() {
            assert_eq!(tag as usize, i);
            unsafe { nw_work_add(&mut work, i as u32, std::ptr::null(), 0, i + 1) };
            assert_eq!(work.summary().count(tag), i + 1);
        }
    }

    #[test]
    fn counts_are_per_operation_and_latest_agent_wins() {
        let mut work = Work::default();
        assert!(nw_work_message(&mut work, 3, true, false, false));
        assert!(!nw_work_message(&mut work, 2, true, false, false));
        assert_eq!(work.summary.active, 4);
        for kind in [
            Kind::Read,
            Kind::Read,
            Kind::Added,
            Kind::Mixed,
            Kind::Added,
            Kind::Agent,
            Kind::Agent,
        ] {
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

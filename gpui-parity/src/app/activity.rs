//! A single state per slot drives both the overview counts and its filters.
use super::*;
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Activity {
    Dormant,
    #[default]
    Ready,
    Running,
    Approval,
    Response,
    Login,
    Completed,
    Exited,
    Interrupted,
    Failed,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Self::Dormant => "待启动",
            Self::Ready => "就绪",
            Self::Running => "执行中",
            Self::Approval => "等待授权",
            Self::Response => "等待输入",
            Self::Login => "等待登录",
            Self::Completed => "已完成",
            Self::Exited => "已退出（0）",
            Self::Interrupted => "已中断",
            Self::Failed => "执行出错",
        }
    }
    pub fn color(self) -> u32 {
        match self {
            Self::Running => theme_accent(),
            Self::Approval | Self::Response | Self::Login => AMBER,
            Self::Failed => theme_palette().swatches[4],
            Self::Ready | Self::Completed if theme_index() == 0 => theme_accent(),
            Self::Ready | Self::Completed => theme_palette().swatches[2],
            _ => theme_muted(),
        }
    }
    pub fn matches(self, filter: OverviewFilter) -> bool {
        match filter {
            OverviewFilter::All => true,
            OverviewFilter::Running => self == Self::Running,
            OverviewFilter::Waiting => {
                matches!(self, Self::Approval | Self::Response | Self::Login)
            }
            OverviewFilter::Done => matches!(self, Self::Completed | Self::Exited),
        }
    }
    pub fn program(app: &str, payload: &str) -> Option<Self> {
        if payload == "state=clear" {
            return Some(Self::Ready);
        }
        let mut parts = payload.split(':');
        let state = parts.next()?;
        let mut matches = false;
        let mut kind = None;
        for field in parts {
            if field.starts_with("id=") {
                return None;
            }
            if let Some(value) = field.strip_prefix("app=") {
                if value != app {
                    return None;
                }
                matches = true;
            }
            if let Some(value) = field.strip_prefix("kind=") {
                kind = Some(value);
            }
        }
        if !matches {
            return None;
        }
        Some(match state {
            "state=idle" => Self::Ready,
            "state=working" => Self::Running,
            "state=done" => Self::Completed,
            "state=error" => Self::Failed,
            "state=blocked" => match kind {
                Some("permission") => Self::Approval,
                Some("auth") => Self::Login,
                _ => Self::Response,
            },
            _ => return None,
        })
    }
}

impl Slot {
    pub(super) fn activity(&self) -> Activity {
        match &self.kind {
            Kind::Chat(c) if c.pending.is_some() => Activity::Approval,
            Kind::Chat(c) if !c.questions.is_empty() => Activity::Response,
            Kind::Chat(c) if c.busy => Activity::Running,
            Kind::Chat(c) if c.failed => Activity::Failed,
            Kind::Chat(c) if c.interrupted => Activity::Interrupted,
            Kind::Chat(c) if c.completed => Activity::Completed,
            Kind::Chat(_) => Activity::Ready,
            Kind::Cli(_, None) => Activity::Dormant,
            Kind::Cli(_, Some(t)) => t.activity(),
        }
    }
}

impl Project {
    // The history index can include a thread that was resumed after indexing.
    pub(super) fn saved_indices(&self) -> impl Iterator<Item = usize> + '_ {
        let mut seen: HashSet<&str> = self
            .slots
            .iter()
            .filter_map(|s| match &s.kind {
                Kind::Chat(c) => c.id.as_deref(),
                Kind::Cli(..) => s
                    .terminal_spec
                    .as_ref()?
                    .metadata
                    .get("codexSessionID")?
                    .as_str(),
            })
            .collect();
        self.history
            .iter()
            .enumerate()
            .filter_map(move |(i, item)| {
                (!item.id.is_empty() && seen.insert(&item.id)).then_some(i)
            })
    }
}

// Each project owns its index so a reorder, closure or restoration can never
// associate one project's completion flags with another project's slots.
use workbench_core::session_index as sessions;

#[derive(Default)]
pub(super) struct ProjectStatus {
    index: sessions::Index,
    previous: Vec<sessions::Slot>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Alert {
    Attention,
    Failed,
    Completed,
}

impl Alert {
    pub const ALL: [Self; 3] = [Self::Attention, Self::Failed, Self::Completed];
    pub fn label(self) -> &'static str {
        match self {
            Self::Attention => "待处理",
            Self::Failed => "出错",
            Self::Completed => "新完成",
        }
    }
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Attention => "hand.raised.fill",
            Self::Failed => "exclamationmark.triangle.fill",
            Self::Completed => "checkmark.circle.fill",
        }
    }
    pub fn ink(self) -> u32 {
        theme_palette().swatches[if self == Self::Completed { 2 } else { 3 }]
    }
    pub fn count(self, counts: sessions::Counts) -> usize {
        match self {
            Self::Attention => counts.attention,
            Self::Failed => counts.failed,
            Self::Completed => counts.unread,
        }
    }
    pub fn first(self, projects: &[Project]) -> Option<(usize, Uuid)> {
        projects.iter().enumerate().find_map(|(i, p)| {
            p.slots
                .iter()
                .find(|s| match self {
                    Self::Attention => s.activity().matches(OverviewFilter::Waiting),
                    Self::Failed => s.activity() == Activity::Failed,
                    Self::Completed => p.status.index.is_unread(0, *s.id.as_bytes()),
                })
                .map(|slot| (i, slot.id))
        })
    }
}

impl Slot {
    fn status_snapshot(&self, selected: Option<Uuid>) -> sessions::Slot {
        let status = self.activity();
        let run = match &self.kind {
            Kind::Chat(chat) => chat.run_version,
            Kind::Cli(_, Some(t)) => t.run_version(),
            _ => 0,
        };
        sessions::Slot {
            id: *self.id.as_bytes(),
            run,
            running: status == Activity::Running,
            attention: status.matches(OverviewFilter::Waiting),
            failed: status == Activity::Failed,
            completed: status.matches(OverviewFilter::Done),
            visible: selected == Some(self.id),
        }
    }
}
impl Project {
    pub(super) fn sync_status(&mut self, current: bool) {
        let visible = if current { self.selected } else { None };
        let status = &mut self.status;
        let mut slots = self.slots.iter().map(|s| s.status_snapshot(visible));
        if status.previous.len() != self.slots.len()
            || !slots.by_ref().eq(status.previous.iter().copied())
        {
            status.previous.clear();
            status
                .previous
                .extend(self.slots.iter().map(|s| s.status_snapshot(visible)));
            status.index.replace(0, &status.previous);
        }
        if let Some(id) = visible {
            status.index.unread(0, *id.as_bytes(), true);
        }
    }
    pub(super) fn counts(&self) -> sessions::Counts {
        self.status.index.counts()
    }
}

impl NullwaveApp {
    pub(super) fn status_counts(&self) -> sessions::Counts {
        let mut total = sessions::Counts::default();
        for p in &self.projects {
            let c = p.counts();
            total.total += c.total;
            total.running += c.running;
            total.attention += c.attention;
            total.failed += c.failed;
            total.unread += c.unread;
        }
        total
    }
}

#[derive(Default)]
pub(super) struct Counts {
    pub all: usize,
    pub running: usize,
    pub approvals: usize,
    pub responses: usize,
    pub done: usize,
}
impl Counts {
    pub fn for_projects(projects: &[Project]) -> Self {
        let mut counts = Self::default();
        for p in projects {
            let saved = p.saved_indices().count();
            counts.all += p.slots.len() + saved;
            counts.done += saved;
            for slot in &p.slots {
                let status = slot.activity();
                counts.running += usize::from(status.matches(OverviewFilter::Running));
                counts.done += usize::from(status.matches(OverviewFilter::Done));
                if status == Activity::Approval {
                    counts.approvals += 1;
                } else if status.matches(OverviewFilter::Waiting) {
                    counts.responses += 1;
                }
            }
        }
        counts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chat::{Event, Questions};

    #[test]
    fn only_new_background_completions_are_unread_and_alerts_follow_the_slot() {
        let mut p = Project::new("/a".into());
        p.slots.push(Slot::new(Kind::Chat(Chat {
            completed: true,
            ..Default::default()
        })));
        let id = p.slots[0].id;
        p.sync_status(false);
        assert_eq!(p.counts().unread, 0);
        let Kind::Chat(chat) = &mut p.slots[0].kind else {
            unreachable!()
        };
        chat.run_version += 1;
        p.sync_status(false);
        let mut projects = [Project::new("/b".into()), p];
        assert_eq!(Alert::Completed.first(&projects), Some((1, id)));
        let p = &mut projects[1];
        p.selected = Some(id);
        p.sync_status(true);
        assert_eq!(p.counts().unread, 0);
        let Kind::Chat(chat) = &mut p.slots[0].kind else {
            unreachable!()
        };
        chat.failed = true;
        p.sync_status(true);
        assert_eq!(Alert::Failed.first(&projects), Some((1, id)));
        assert_eq!(Alert::Completed.first(&projects), None);
    }
    #[test]
    fn live_prompts_take_priority_and_clear_on_resolution() {
        let mut c = Chat {
            busy: true,
            ..Default::default()
        };
        let q = Questions::parse(
            &json!(1),
            &json!({"questions":[{"id":"q","question":"选择"}]}),
        )
        .unwrap();
        c.handle(Event::Input(q));
        let mut slot = Slot::new(Kind::Chat(c));
        assert_eq!(slot.activity(), Activity::Response);
        let change = |s: &mut Slot, e| {
            let Kind::Chat(c) = &mut s.kind else {
                unreachable!()
            };
            c.handle(e);
            s.activity()
        };
        assert_eq!(
            change(&mut slot, Event::Approval(json!(2), "批准".into())),
            Activity::Approval
        );
        assert_eq!(
            change(&mut slot, Event::Resolved(json!(2))),
            Activity::Response
        );
        assert_eq!(
            change(&mut slot, Event::Resolved(json!(1))),
            Activity::Running
        );
        assert_eq!(change(&mut slot, Event::Done), Activity::Completed);
        assert_eq!(
            change(&mut slot, Event::Error("failure".into())),
            Activity::Failed
        );
        assert_eq!(change(&mut slot, Event::Cancelled), Activity::Failed);
        assert!(!slot.activity().matches(OverviewFilter::Done));
    }
    #[test]
    fn counters_match_slots_across_projects_and_skip_resumed_history() {
        let mut a = Project::new("/one".into());
        let mut b = Project::new("/two".into());
        let mut c = Chat {
            busy: true,
            id: Some("active".into()),
            ..Default::default()
        };
        c.handle(Event::Input(Questions {
            id: json!(1),
            items: vec![],
        }));
        a.slots.push(Slot::new(Kind::Chat(c)));
        for id in ["active", "saved", "saved"] {
            a.history.push(History {
                id: id.into(),
                ..Default::default()
            });
        }
        b.slots.push(Slot::new(Kind::Chat(Chat {
            pending: Some((json!(1), "ok".into())),
            busy: true,
            ..Default::default()
        })));
        b.slots.push(Slot::new(Kind::Chat(Chat {
            busy: true,
            ..Default::default()
        })));
        b.slots.push(Slot::new(Kind::Chat(Chat {
            messages: vec![("你".into(), "中断".into())],
            interrupted: true,
            ..Default::default()
        })));
        let projects = [a, b];
        let n = Counts::for_projects(&projects);
        assert_eq!(
            (n.all, n.approvals, n.responses, n.running, n.done),
            (5, 1, 1, 1, 1)
        );
        for (filter, count) in [
            (OverviewFilter::All, n.all),
            (OverviewFilter::Running, n.running),
            (OverviewFilter::Waiting, n.approvals + n.responses),
            (OverviewFilter::Done, n.done),
        ] {
            let visible: usize = projects
                .iter()
                .map(|p| {
                    p.slots
                        .iter()
                        .filter(|s| s.activity().matches(filter))
                        .count()
                        + if Activity::Completed.matches(filter) {
                            p.saved_indices().count()
                        } else {
                            0
                        }
                })
                .sum();
            assert_eq!(count, visible);
        }
    }
}

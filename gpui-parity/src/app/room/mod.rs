use super::*;
mod task_tree;
pub(super) use task_tree::tree;
use workbench_core::collaboration::store::{RoomRun, RoomTaskCursor};

/// A single actionable row in the collaboration inbox.  The inbox is a
/// projection of several durable facets rather than a second source of truth.
/// Keeping the stable object identifiers here lets the view route directly to
/// the task, message, run or artifact without relying on a transient array
/// index after a refresh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum InboxKind {
    Approval,
    Run,
    Message,
    Artifact,
    Task,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct InboxItem {
    pub key: String,
    pub kind: InboxKind,
    pub task_id: Option<String>,
    pub object_id: String,
    pub title: String,
    pub detail: String,
    pub created_at: String,
    pub urgency: u8,
    pub status: String,
}

pub(super) fn status_title(status: &str) -> &'static str {
    match status {
        "planning" => "待开始",
        "running" => "运行中",
        "collaborating" => "协作中",
        "waiting" | "waiting_user" => "待确认",
        "blocked" => "已阻塞",
        "converging" => "收尾中",
        "completed" => "已完成",
        "failed" => "失败",
        "interrupted" => "已中断",
        "paused" => "已暂停",
        "cancelled" => "已取消",
        "queued" => "排队中",
        "pending_review" => "待评审",
        "changes_requested" => "需修改",
        "indeterminate" => "待确认",
        "pending" => "待审批",
        "approved" => "已批准",
        "accepted" => "已接受",
        "rejected" => "已拒绝",
        "conditionally_accepted" => "有条件接受",
        "proposed" => "待确认",
        "archived" => "已归档",
        "draft" => "草稿",
        "superseded" => "已替代",
        "revoked" => "已撤销",
        "active" => "可用",
        "available" | "idle" | "ready" => "空闲",
        "busy" => "忙碌",
        "disabled" => "已停用",
        "offline" => "离线",
        "invited" => "已邀请",
        "open" => "待处理",
        "in_progress" => "处理中",
        "closed" => "已关闭",
        "responded" => "已回复",
        _ => "未标注",
    }
}

pub(super) fn timestamp(value: &str) -> Option<jiff::Timestamp> {
    if let Some(seconds) = value.strip_suffix('Z').and_then(|v| v.parse::<i64>().ok()) {
        jiff::Timestamp::from_second(seconds).ok()
    } else {
        value.parse().ok()
    }
}

pub(super) fn local_date(value: &str, short: bool) -> String {
    let Some(stamp) = timestamp(value) else {
        return "—".into();
    };
    let date = stamp.to_zoned(jiff::tz::TimeZone::system());
    if short {
        format!("{:02}:{:02}", date.hour(), date.minute())
    } else {
        format!(
            "{:02}/{:02} {:02}:{:02}",
            date.month(),
            date.day(),
            date.hour(),
            date.minute()
        )
    }
}

fn value_text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn excerpt(text: &str, limit: usize) -> String {
    let end = text
        .char_indices()
        .nth(limit)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    text[..end].to_owned()
}

/// Build the inbox from durable snapshot facets.  Ordering is intentionally
/// deterministic and places items that can block a task before informational
/// updates.  This mirrors the run dock policy and makes a refresh preserve the
/// user's visual focus.
pub(super) fn inbox_items(
    snapshot: &store::CollaborationWorkspaceData,
    tasks: &[store::CollaborationTaskRow],
) -> Vec<InboxItem> {
    let mut items = Vec::new();
    for approval in &snapshot.approvals {
        let Some(id) = approval["id"].as_str() else {
            continue;
        };
        items.push(InboxItem {
            key: format!("approval:{id}"),
            kind: InboxKind::Approval,
            task_id: approval["taskId"].as_str().map(str::to_owned),
            object_id: id.to_owned(),
            title: value_text(approval, "title"),
            detail: value_text(approval, "detail"),
            created_at: value_text(approval, "createdAt"),
            urgency: 0,
            status: value_text(approval, "status"),
        });
    }
    for run in &snapshot.dock {
        let id = run.id.as_str();
        let status = run.status.as_str();
        if !matches!(status, "failed" | "interrupted" | "waiting" | "blocked") {
            continue;
        }
        let detail = run.reason.clone().unwrap_or_else(|| {
            match status {
                "waiting" => "等待用户处理后才能继续",
                "blocked" => "运行被依赖或权限阻塞",
                _ => "运行没有完成，请查看现场并决定是否重试",
            }
            .to_owned()
        });
        items.push(InboxItem {
            key: format!("run:{id}"),
            kind: InboxKind::Run,
            task_id: Some(run.task_id.clone()),
            object_id: id.to_owned(),
            title: format!("{} · {}", run.name, status_title(status)),
            detail,
            created_at: run.created_at.clone(),
            urgency: if matches!(status, "failed" | "interrupted") {
                1
            } else {
                2
            },
            status: status.to_owned(),
        });
    }
    for message in &snapshot.inbox_messages {
        let Some(id) = message["id"].as_str() else {
            continue;
        };
        let status = value_text(message, "status");
        let addressed = message["recipientId"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
            || message["mentionedAgentIds"]
                .as_array()
                .is_some_and(|ids| !ids.is_empty());
        if !addressed || !matches!(status.as_str(), "open" | "in_progress") {
            continue;
        }
        items.push(InboxItem {
            key: format!("message:{id}"),
            kind: InboxKind::Message,
            task_id: message["taskId"].as_str().map(str::to_owned),
            object_id: id.to_owned(),
            title: if status == "in_progress" {
                "成员正在处理消息".into()
            } else {
                "消息等待处理".into()
            },
            detail: excerpt(&value_text(message, "content"), 240),
            created_at: value_text(message, "createdAt"),
            urgency: match message["priority"].as_str() {
                Some("urgent" | "critical") => 0,
                Some("high") => 1,
                Some("low") => 5,
                _ => 3,
            },
            status,
        });
    }
    for artifact in &snapshot.inbox_artifacts {
        let Some(id) = artifact["id"].as_str() else {
            continue;
        };
        let status = value_text(artifact, "status");
        if !matches!(
            status.as_str(),
            "pending_review" | "changes_requested" | "indeterminate"
        ) {
            continue;
        }
        items.push(InboxItem {
            key: format!("artifact:{id}"),
            kind: InboxKind::Artifact,
            task_id: artifact["taskId"].as_str().map(str::to_owned),
            object_id: id.to_owned(),
            title: value_text(artifact, "title"),
            detail: status_title(&status).to_owned(),
            created_at: value_text(artifact, "createdAt"),
            urgency: 4,
            status,
        });
    }
    for task in tasks {
        if !matches!(task.status.as_str(), "waiting_user" | "blocked") {
            continue;
        }
        // A waiting run already explains the same blockage.  Avoid presenting
        // two cards for one state while still surfacing tasks blocked by a
        // dependency or a policy without a run row.
        let has_run = items.iter().any(|item| {
            item.kind == InboxKind::Run && item.task_id.as_deref() == Some(task.id.as_str())
        });
        if has_run {
            continue;
        }
        items.push(InboxItem {
            key: format!("task:{}", task.id),
            kind: InboxKind::Task,
            task_id: Some(task.id.clone()),
            object_id: task.id.clone(),
            title: task.title.clone(),
            detail: if task.status == "waiting_user" {
                "任务等待你的决定".into()
            } else {
                "任务被阻塞，查看依赖和运行记录".into()
            },
            created_at: snapshot
                .tasks
                .iter()
                .find(|t| t.id == task.id)
                .map(|t| t.updated_at.clone())
                .unwrap_or_default(),
            urgency: 2,
            status: task.status.clone(),
        });
    }
    items.sort_by_cached_key(|item| {
        (
            item.urgency,
            std::cmp::Reverse(timestamp(&item.created_at)),
            item.key.clone(),
        )
    });
    items
}

#[derive(Default)]
pub(super) struct Inbox {
    pub items: Vec<InboxItem>,
    newest: Vec<usize>,
}
impl Inbox {
    pub fn new(
        snapshot: &store::CollaborationWorkspaceData,
        tasks: &[store::CollaborationTaskRow],
    ) -> Self {
        let items = inbox_items(snapshot, tasks);
        let mut newest = (0..items.len()).collect::<Vec<_>>();
        newest.sort_by_cached_key(|&i| std::cmp::Reverse(timestamp(&items[i].created_at)));
        Self { items, newest }
    }
}
impl InboxItem {
    pub fn dismissible(&self) -> bool {
        matches!(self.kind, InboxKind::Message)
            || (self.kind == InboxKind::Run && self.urgency == 1)
    }
}
impl State {
    pub fn inbox_rows(&self) -> impl Iterator<Item = &InboxItem> {
        (0..self.inbox.items.len())
            .map(|i| {
                &self.inbox.items[if self.inbox_newest {
                    self.inbox.newest[i]
                } else {
                    i
                }]
            })
            .filter(|item| {
                !self.inbox_dismissed.contains(&item.key)
                    && (!self.inbox_unread_only || !self.inbox_read.contains(&item.key))
            })
    }
    pub fn unread(&self) -> usize {
        self.inbox
            .items
            .iter()
            .filter(|item| {
                !self.inbox_dismissed.contains(&item.key) && !self.inbox_read.contains(&item.key)
            })
            .count()
    }
    pub fn clear_read(&mut self) {
        for item in &self.inbox.items {
            if item.dismissible() && self.inbox_read.contains(&item.key) {
                self.inbox_dismissed.insert(item.key.clone());
                self.inbox_expanded.remove(&item.key);
            }
        }
        self.inbox_page = 0;
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Planning,
    Running,
    Pending,
    Failed,
    Done,
    Closed,
}
impl Filter {
    pub fn title(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Planning => "待开始",
            Self::Running => "进行中",
            Self::Pending => "待处理",
            Self::Failed => "失败",
            Self::Done => "完成",
            Self::Closed => "已取消",
        }
    }
    pub fn matches(self, s: &str) -> bool {
        match self {
            Self::All => true,
            Self::Planning => s == "planning",
            Self::Running => matches!(s, "collaborating" | "converging"),
            Self::Pending => matches!(s, "paused" | "blocked" | "waiting_user"),
            Self::Failed => s == "failed",
            Self::Done => s == "completed",
            Self::Closed => s == "cancelled",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Planning,
            Self::Planning => Self::Running,
            Self::Running => Self::Pending,
            Self::Pending => Self::Failed,
            Self::Failed => Self::Done,
            Self::Done => Self::Closed,
            Self::Closed => Self::All,
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    pub collapsed: std::collections::HashSet<String>,
    /// Local projection state for the activity center. Durable collaboration
    /// facts remain in the store, while read and dismissal state belongs to
    /// the current project and can never alter the server snapshot.
    pub inbox: Inbox,
    pub open_artifact: Option<String>,
    pub timeline_page: usize,
    pub relation_page: usize,
    pub member_page: usize,
    pub artifact_page: usize,
    pub memory_pending_page: usize,
    pub memory_active_page: usize,
    pub package_page: usize,
    pub expanded_rows: std::collections::HashSet<String>,
    pub inbox_page: usize,
    pub inbox_unread_only: bool,
    pub inbox_newest: bool,
    pub timeline_runs: bool,
    pub timeline_project: bool,
    pub inbox_read: std::collections::HashSet<String>,
    pub inbox_dismissed: std::collections::HashSet<String>,
    pub inbox_expanded: std::collections::HashSet<String>,
    /// Stable section and row ids keep disclosure state intact across a
    /// refresh or a reordered snapshot.
    pub collapsed_sections: std::collections::HashSet<String>,
    pub expanded_runs: std::collections::HashSet<String>,
    pub dock_cursor: Option<String>,
    pub inspector_collapsed: bool,
    /// Quick-open freezes the candidate universe while the search field is
    /// active. Background refreshes can update task facts without moving the
    /// user's keyboard selection underneath them.
    pub quick_open_candidates: Option<Vec<String>>,
    pub query: String,
    pub filter: Filter,
    /// The task row that owns keyboard focus.  It is separate from the open
    /// task so arrow-key navigation never changes the discussion until Return
    /// is pressed.
    pub task_cursor: Option<String>,
    pub cursor: Option<RoomTaskCursor>,
    pub paged: bool,
    pub dock_open: bool,
    pub opening: Option<RoomRun>,
    pub loading: bool,
    pub error: Option<String>,
    pub pending: std::collections::HashSet<String>,
    /// Failed or interrupted runs the user has explicitly acknowledged in
    /// the local dock.  The durable run remains in SQLite and is still
    /// visible in the task timeline, while the dock stays focused on work
    /// that still needs attention.
    pub dismissed_runs: std::collections::HashSet<String>,
    pub docs: std::collections::HashMap<String, Arc<markdown::Reading>>,
    // Long messages are rendered a page at a time. The cache key includes the
    // page number so opening a 64 MiB message never builds one giant view tree.
    pub page_docs: std::collections::HashMap<(String, usize), Arc<markdown::Reading>>,
    pub pages: std::collections::HashMap<String, usize>,
    pub page_loading: std::collections::HashSet<(String, usize)>,
}

/// Move through the currently visible task rows without relying on the
/// backing query order.  The returned id is stable across a refresh and can be
/// used by the caller after it verifies the same project is still active.
pub(super) fn move_task_cursor(
    rows: &[store::CollaborationTaskRow],
    collapsed: &std::collections::HashSet<String>,
    query: &str,
    filter: Filter,
    current: Option<&str>,
    delta: i32,
) -> Option<String> {
    move_task_cursor_with_candidates(rows, collapsed, query, filter, current, delta, None)
}

pub(super) fn move_task_cursor_with_candidates(
    rows: &[store::CollaborationTaskRow],
    collapsed: &std::collections::HashSet<String>,
    query: &str,
    filter: Filter,
    current: Option<&str>,
    delta: i32,
    candidates: Option<&[String]>,
) -> Option<String> {
    let visible = tree(rows, collapsed, query, filter);
    let visible = visible
        .into_iter()
        .filter(|node| {
            candidates.is_none_or(|ids| {
                rows.get(node.index)
                    .is_some_and(|row| ids.iter().any(|id| id == &row.id))
            })
        })
        .collect::<Vec<_>>();
    if visible.is_empty() {
        return None;
    }
    let current = current.and_then(|id| {
        visible
            .iter()
            .position(|node| rows.get(node.index).is_some_and(|row| row.id == id))
    });
    let index = match current {
        Some(index) if delta < 0 => index.saturating_sub(1),
        Some(index) => (index + 1).min(visible.len() - 1),
        None if delta < 0 => visible.len() - 1,
        None => 0,
    };
    rows.get(visible[index].index).map(|row| row.id.clone())
}

pub(super) fn move_dock_cursor(
    runs: &[RoomRun],
    dismissed: &std::collections::HashSet<String>,
    current: Option<&str>,
    delta: i32,
) -> Option<String> {
    let visible = runs
        .iter()
        .filter(|run| !dismissed.contains(&run.id))
        .collect::<Vec<_>>();
    if visible.is_empty() {
        return None;
    }
    let current = current.and_then(|id| visible.iter().position(|run| run.id == id));
    let index = match current {
        Some(index) if delta < 0 => index.saturating_sub(1),
        Some(index) => (index + 1).min(visible.len() - 1),
        None if delta < 0 => visible.len() - 1,
        None => 0,
    };
    Some(visible[index].id.clone())
}

pub(super) fn preview(
    messages: &[Value],
    cancel: &AtomicBool,
) -> std::collections::HashMap<String, Arc<markdown::Reading>> {
    let mut docs = std::collections::HashMap::new();
    for m in messages {
        if cancel.load(Ordering::Acquire) {
            break;
        }
        let (Some(id), Some(body)) = (m["id"].as_str(), m["content"].as_str()) else {
            continue;
        };
        if body.len() <= markdown::MAX_RENDERED_LINE_BYTES
            && body.lines().take(65).count() <= 64
            && let Some(doc) =
                markdown::Reading::parse_reply(body, &|| cancel.load(Ordering::Acquire))
            && doc.lines.len() <= 64
        {
            docs.insert(id.to_owned(), Arc::new(doc));
        }
    }
    docs
}

// Floor the same absolute boundary on both adjacent pages, including emoji.
pub(super) fn page(body: &str, number: usize) -> (&str, usize, usize) {
    let size = markdown::MAX_RENDERED_LINE_BYTES;
    let count = body.len().div_ceil(size).max(1);
    let n = number.min(count - 1);
    let a = body.floor_char_boundary(n * size);
    let b = body.floor_char_boundary(((n + 1) * size).min(body.len()));
    (&body[a..b], n, count)
}

impl NullwaveApp {
    pub(super) fn room_show_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Room)
            || self.project().map(|p| &p.root) != self.room_project.as_ref()
        {
            return;
        }
        self.focus(Field::None);
        self.room.quick_open_candidates = None;
        self.room.task_cursor = Some(id.to_owned());
        self.room_section = RoomSection::Discussion;
        self.room.opening = None;
        if self.room_task_id.as_deref() != Some(id) || self.collaboration_snapshot.is_none() {
            self.change_channel(self.room_project.clone(), Some(id.to_owned()));
            self.refresh_room(cx);
        }
        cx.notify();
    }
    pub(super) fn room_show_run(&mut self, run: &RoomRun, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Room)
            || !self.collaboration_snapshot.as_ref().is_some_and(|s| {
                s.dock.iter().any(|r| {
                    r.id == run.id
                        && r.attempt == run.attempt
                        && r.thread == run.thread
                        && r.task_id == run.task_id
                })
            })
        {
            return;
        }
        self.room_show_task(&run.task_id, cx);
        self.room.opening = Some(run.clone());
        if self.collaboration_snapshot.is_some() {
            self.room_finish_open(cx);
        }
    }
    pub(super) fn room_finish_open(&mut self, cx: &mut Context<Self>) {
        let Some(run) = self.room.opening.take() else {
            return;
        };
        if self.room_task_id.as_deref() != Some(&run.task_id)
            || self.room_project.as_ref() != self.project().map(|p| &p.root)
        {
            return;
        }
        let Some(thread) = run.thread else {
            return;
        };
        if !self.collaboration_snapshot.as_ref().is_some_and(|s| {
            s.runs.iter().chain(s.messages.iter()).any(|v| {
                v["taskId"] == run.task_id
                    && ((v["id"] == run.id
                        && v["input"]["sessionThreadId"] == thread
                        && v["attempt"] == run.attempt)
                        || v["sessionThreadId"] == thread)
            }) || s.dock.iter().any(|r| {
                r.id == run.id
                    && r.attempt == run.attempt
                    && r.thread.as_deref() == Some(&thread)
                    && r.task_id == run.task_id
            })
        }) {
            self.notice = "工作会话状态已改变，请重新打开".into();
            return;
        }
        self.room_open_thread(run.agent_id, thread, cx);
    }
    pub(super) fn room_live_slot(&self, run: &RoomRun) -> Option<Uuid> {
        let p = self
            .project()
            .filter(|p| Some(&p.root) == self.room_project.as_ref())?;
        p.slots.iter().find(|slot|slot.collaboration_run.as_ref().is_some_and(|link|!link.finished && link.task_id==run.task_id && link.agent_id==run.agent_id && link.run_id==run.id)
            && matches!(&slot.kind,Kind::Chat(c) if c.busy && run.thread.as_ref().is_none_or(|t|c.id.as_ref()==Some(t)))).map(|slot|slot.id)
    }
    pub(super) fn room_stop_run(&mut self, run: &RoomRun, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Room)
            || !self.collaboration_snapshot.as_ref().is_some_and(|s| {
                s.dock.iter().any(|r| {
                    r.id == run.id
                        && r.attempt == run.attempt
                        && r.thread == run.thread
                        && !matches!(r.status.as_str(), "failed" | "interrupted")
                })
            })
        {
            return;
        }
        if let Some(id) = self.room_live_slot(run) {
            self.notice = match self.request_slot(id, Some(Request::Stop), cx) {
                Ok(_) => "已请求停止 Agent 运行".into(),
                Err(e) => format!("停止失败 · {e}"),
            };
        } else {
            self.notice = "无法确认本地运行状态".into();
        }
        cx.notify();
    }

    pub(super) fn room_dismiss_run(&mut self, run: &RoomRun, cx: &mut Context<Self>) {
        if !matches!(run.status.as_str(), "failed" | "interrupted") {
            return;
        }
        self.room.dismissed_runs.insert(run.id.clone());
        if self.room.dock_cursor.as_deref() == Some(run.id.as_str()) {
            self.room.dock_cursor = None;
        }
        self.notice = "已从运行总览隐藏，完整记录仍保留在任务时间线".into();
        cx.notify();
    }

    /// Prepare one bounded Markdown document per visible message page. Long
    /// messages stay lazy and never become a single giant GPUI element tree.
    pub(super) fn room_prepare_page_docs(&mut self, cx: &Context<Self>) {
        let sources = self
            .collaboration_snapshot
            .as_ref()
            .map(|snapshot| {
                snapshot
                    .messages
                    .iter()
                    .filter_map(|message| {
                        Some((
                            message["id"].as_str()?.to_owned(),
                            message["content"].as_str()?.to_owned(),
                        ))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        self.room_prepare_sources(sources, cx);
    }

    /// Schedule Markdown parsing for non-message bodies such as artifact
    /// versions.  The same bounded page cache is shared with discussions so a
    /// large artifact never blocks the GPUI render pass either.
    pub(super) fn room_prepare_sources(
        &mut self,
        sources: Vec<(String, String)>,
        cx: &Context<Self>,
    ) {
        let Some(expected_root) = self.room_project.clone() else {
            return;
        };
        let mut needed = Vec::new();
        for (id, body) in sources {
            if self.room.docs.contains_key(&id) {
                continue;
            }
            let page_number = self.room.pages.get(&id).copied().unwrap_or_default();
            let (slice, page_number, _) = page(&body, page_number);
            let key = (id, page_number);
            if !self.room.page_docs.contains_key(&key) && self.room.page_loading.insert(key.clone())
            {
                needed.push((key, slice.to_owned()));
            }
        }
        for ((id, page_number), source) in needed {
            let key = (id.clone(), page_number);
            let expected_root = expected_root.clone();
            let expected_task = self.room_task_id.clone();
            let task = cx.background_spawn(async move {
                markdown::Reading::parse_reply(&source, &|| false).map(Arc::new)
            });
            cx.spawn(async move |this, cx| {
                let document = task.await;
                let _ = this.update(cx, |app, cx| {
                    app.room.page_loading.remove(&key);
                    if app.panel != Some(Panel::Room)
                        || app.room_project.as_ref() != Some(&expected_root)
                        || app.room_task_id != expected_task
                    {
                        return;
                    }
                    if let Some(document) = document {
                        app.room.page_docs.insert(key, document);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_dates_accept_both_store_and_iso_times() {
        assert_eq!(timestamp("1735689600Z"), timestamp("2025-01-01T00:00:00Z"));
        assert_eq!(local_date("1735689600Z", false).len(), 11);
        assert_eq!(local_date("bad", false), "—");
    }
    #[test]
    fn long_unicode_pages_round_trip() {
        let source = "a🙂换行
"
        .repeat(10000);
        assert_eq!(
            (0..page(&source, 0).2)
                .map(|i| page(&source, i).0)
                .collect::<String>(),
            source
        );
        assert_eq!(page("", usize::MAX), ("", 0, 1));
    }

    #[test]
    fn inbox_projection_keeps_blocking_items_before_requests() {
        let snapshot = store::CollaborationWorkspaceData {
            approvals: vec![serde_json::json!({
                "id": "approval-1",
                "taskId": "task-1",
                "title": "确认写入",
                "detail": "需要确认",
                "createdAt": "30Z"
            })],
            dock: vec![RoomRun {
                id: "run-1".into(),
                task_id: "task-1".into(),
                title: "测试任务".into(),
                agent_id: "agent-1".into(),
                name: "开发 Agent".into(),
                status: "failed".into(),
                thread: None,
                attempt: 1,
                created_at: "42Z".into(),
                reason: Some("编译失败".into()),
            }],
            inbox_messages: vec![serde_json::json!({
                "id": "message-1",
                "taskId": "task-1",
                "status": "open",
                "recipientId": "agent-1",
                "content": "请继续检查"
            })],
            ..Default::default()
        };
        let rows = vec![store::CollaborationTaskRow {
            id: "task-1".into(),
            parent_id: None,
            title: "任务".into(),
            objective: String::new(),
            status: "waiting_user".into(),
            revision: 0,
        }];
        let items = inbox_items(&snapshot, &rows);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].kind, InboxKind::Approval);
        assert_eq!(items[1].kind, InboxKind::Run);
        assert_eq!(items[2].kind, InboxKind::Message);
        assert_eq!(items[0].key, "approval:approval-1");
    }

    #[test]
    fn inbox_keeps_protected_actions_when_clearing_read_rows() {
        let snapshot = store::CollaborationWorkspaceData {
            approvals: vec![
                serde_json::json!({"id":"approval","status":"pending","createdAt":"10Z"}),
            ],
            dock: vec![RoomRun {
                id: "run".into(),
                task_id: "other-task".into(),
                title: "任务".into(),
                agent_id: "agent".into(),
                name: "开发".into(),
                status: "failed".into(),
                thread: None,
                attempt: 1,
                created_at: "20Z".into(),
                reason: None,
            }],
            inbox_messages: vec![
                serde_json::json!({"id":"message","taskId":"task","status":"open","recipientId":"agent","content":"继续"}),
            ],
            ..Default::default()
        };
        let tasks = vec![store::CollaborationTaskRow {
            id: "task".into(),
            parent_id: None,
            title: "任务".into(),
            objective: String::new(),
            status: "waiting_user".into(),
            revision: 0,
        }];
        let mut state = State {
            inbox: Inbox::new(&snapshot, &tasks),
            ..Default::default()
        };
        assert_eq!(state.unread(), 4);
        state.inbox_read.extend([
            "approval:approval".into(),
            "run:run".into(),
            "message:message".into(),
        ]);
        state.clear_read();
        let visible = state
            .inbox_rows()
            .map(|item| item.key.as_str())
            .collect::<Vec<_>>();
        assert!(visible.contains(&"approval:approval"));
        assert!(visible.contains(&"task:task"));
        assert!(!visible.contains(&"run:run"));
        assert!(!visible.contains(&"message:message"));
    }

    #[test]
    fn dock_cursor_uses_stable_ids_and_skips_dismissed_runs() {
        let runs = vec![
            RoomRun {
                id: "run-a".into(),
                task_id: "task".into(),
                title: "A".into(),
                agent_id: "agent".into(),
                name: "Agent".into(),
                status: "failed".into(),
                thread: None,
                attempt: 1,
                created_at: "42Z".into(),
                reason: None,
            },
            RoomRun {
                id: "run-b".into(),
                task_id: "task".into(),
                title: "B".into(),
                agent_id: "agent".into(),
                name: "Agent".into(),
                status: "running".into(),
                thread: None,
                attempt: 1,
                created_at: "42Z".into(),
                reason: None,
            },
        ];
        let dismissed = std::collections::HashSet::from(["run-a".to_owned()]);
        assert_eq!(
            move_dock_cursor(&runs, &dismissed, None, 1),
            Some("run-b".into())
        );
        assert_eq!(
            move_dock_cursor(&runs, &dismissed, Some("run-b"), 1),
            Some("run-b".into())
        );
    }
}

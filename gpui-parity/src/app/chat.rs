//! One stdio transport per active conversation. An idle restored tab has no process.
use super::{
    schedule::Agent,
    store::{self, History},
};
mod claude;
mod collaboration;
mod follow;
mod prompt;
mod status;
mod transcript;
mod work;
use anyhow::{Context, Result, ensure};
use prompt::queue_item;
pub use prompt::{Attachment, IMAGE_BYTES, Questions, Skill, Submission};
use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
use serde_json::{Value, json};
use std::{
    hash::{Hash, Hasher},
    io::{ErrorKind, Read, Write},
    os::unix::process::CommandExt,
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{SyncSender, TryRecvError, sync_channel},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;
pub(super) use work::{
    ActivityPreview, DetailLabel, GROUPED_COPY_LIMIT, GROUPED_PREVIEW_LIMIT, Operation, WorkGroup,
    grouped_field, grouped_preview_text,
};

pub enum Request {
    Release,
    Steer {
        id: String,
        message: Submission,
    },
    Queue(Submission),
    QueueWithId {
        id: String,
        message: Submission,
    },
    QueueRemove(String),
    QueueReorder(Vec<String>),
    QueueStart(Option<String>),
    QueueList,
    Review,
    Send(String),
    Compose(Submission),
    Skills(PathBuf),
    ComposerRpc {
        token: String,
        method: String,
        params: Value,
    },
    Answer(Value, Value),
    Scheduled(String, Option<String>, Option<String>),
    Stop,
    Decision(Value, bool),
}
pub enum Event {
    Released,
    ReadOnly(Option<String>),
    Snapshot(Vec<Event>),
    Turn(String),
    StatusHeader(String),
    Ready(String),
    Model(Option<String>, Option<String>),
    Settings(Value),
    ContextWindow(u64),
    Sources(super::inspector::Parts),
    Skills(Vec<Skill>),
    ComposerRpc(String, Result<Vec<Value>, String>),
    Input(Questions),
    Resolved(Value),
    StreamEnd,
    Started(String),
    SteerAccepted(String),
    SteerFailed(String, Submission, String),
    QueueAdded(String, QueueItem),
    QueueFailed(String, Submission, String),
    QueueChanged(Vec<QueueItem>),
    QueueError(String),
    Cancelled,
    ApprovalCancelled,
    RoomChanged,
    Text(String, String),
    Work(Operation),
    WorkOutput {
        turn: String,
        id: String,
        text: String,
        progress: bool,
    },
    Append(String),
    Approval(Value, String),
    Usage(u64, Option<store::RolloutUsageSample>),
    Error(String),
    Done,
    Closed,
}
#[derive(Clone, Debug)]
pub struct CollaborationPolicy {
    pub data: PathBuf,
    pub project: PathBuf,
    pub agent_id: String,
    pub task_id: String,
    pub run_id: String,
    pub workspace_mode: String,
    pub file_write_mode: String,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Switch {
    Desktop,
    Cli,
    Retry,
}

#[derive(Default)]
pub struct Chat {
    pub(super) markdown_cache: std::cell::RefCell<std::collections::VecDeque<MarkdownCacheEntry>>,
    pub(super) transcript: transcript::Transcript,
    pub(super) text_selection: super::text_selection::Selection,
    pub(super) visible: Arc<AtomicBool>,
    pub(super) read_only: bool,
    pub(super) read_error: Option<String>,
    pub(super) switching: Option<Switch>,
    pub(super) released: bool,
    pub(super) connecting: bool,
    pub revision: std::sync::Mutex<Option<Arc<AtomicBool>>>,
    pub images: Vec<Attachment>,
    pub preparing: bool,
    pub skills: Option<Vec<Skill>>,
    pub composer_responses: std::collections::HashMap<String, Result<Vec<Value>, String>>,
    pub model: Option<String>,
    pub model_provider: Option<String>,
    pub permissions: Option<String>,
    pub collaboration_mode: Option<Value>,
    pub skills_pending: bool,
    pub selected_skills: Vec<Skill>,
    pub questions: std::collections::VecDeque<Questions>,
    pub queued: std::collections::VecDeque<Submission>,
    pub server_queue: Vec<QueueItem>,
    pub(super) pending_queue: std::collections::HashMap<String, Submission>,
    pub pending_steers: std::collections::VecDeque<PendingSteer>,
    pub(super) pending_user_echo: Option<String>,
    pub(super) retry_steer: bool,
    pub awaiting: Option<Submission>,
    pub stream_open: bool,
    pub paused: bool,
    pub(super) log: std::cell::OnceCell<gpui::ListState>,
    pub expanded: std::collections::HashSet<usize>,
    pub(super) work: std::collections::BTreeMap<usize, WorkGroup>,
    // Keep the original instant stable for WeChat turn tracking, even while
    // the visible timer is paused for a decision.
    pub started_at: Option<Instant>,
    pub(super) status: status::TurnStatus,
    pub run_version: u64,
    pub interrupted: bool,
    pub completed: bool,
    pub failed: bool,
    pub agent: Agent,
    pub stopping: bool,
    pub id: Option<String>,
    pub title: String,
    pub draft: String,
    pub messages: Vec<(String, String)>,
    pub(super) history_bytes: usize,
    pub(super) history_trimmed: bool,
    pub pending: Option<(Value, String)>,
    pub busy: bool,
    pub turn: Option<String>,
    pub reported_model: Option<String>,
    pub effort: Option<String>,
    pub context_window: Option<u64>,
    pub disk_usage: Option<super::inspector::Usage>,
    pub source_parts: std::collections::BTreeMap<usize, super::inspector::Parts>,
    pub estimate: workbench_core::TokenEstimate,
    pub tokens: u64,
    pub live_usage: Vec<(u64, store::RolloutUsageSample)>,
    pub(super) tx: Option<SyncSender<Request>>,
}
pub(super) struct MarkdownCacheEntry {
    index: usize,
    source: String,
    rendered: Option<Arc<super::markdown::Reading>>,
    bytes: usize,
}
// A single 16+ MiB reply needs both its source and rendered row index. Keep
// enough room for one such document and evict older entries by LRU.
// Charge even empty rows, so the message index is bounded as well as the text.
const ROW_COST: usize = 2048;
const HISTORY_BUDGET: usize = 128 * 1024 * 1024;
const MARKDOWN_CACHE_BYTES: usize = 96 * 1024 * 1024;

pub struct PendingSteer {
    pub id: String,
    pub preview: String,
    pub image_count: usize,
    pub accepted: bool,
    message: Submission,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueItem {
    pub id: String,
    pub client_id: String,
    pub preview: String,
    pub image_count: usize,
}
enum QueueRpc {
    Add(String, Submission),
    List,
    Update,
}
impl Chat {
    pub(super) fn clear_markdown(&mut self) {
        self.text_selection.clear();
        self.transcript.clear();
        self.markdown_cache.get_mut().clear();
    }

    pub(super) fn cached_markdown(
        &self,
        index: usize,
        source: &str,
    ) -> Option<Arc<super::markdown::Reading>> {
        let mut cache = self.markdown_cache.borrow_mut();
        let position = cache
            .iter()
            .position(|entry| entry.index == index && entry.source == source)?;
        let entry = cache
            .remove(position)
            .expect("located Markdown cache entry");
        let rendered = entry.rendered.clone();
        cache.push_back(entry);
        rendered
    }

    pub(super) fn store_markdown(
        &self,
        index: usize,
        source: &str,
        rendered: Option<Arc<super::markdown::Reading>>,
    ) {
        let bytes = source.len() + rendered.as_ref().map_or(0, |doc| doc.memory_cost());
        if bytes > MARKDOWN_CACHE_BYTES {
            return;
        }
        let mut cache = self.markdown_cache.borrow_mut();
        cache.retain(|entry| entry.index != index);
        let mut used = cache.iter().map(|entry| entry.bytes).sum::<usize>();
        while used.saturating_add(bytes) > MARKDOWN_CACHE_BYTES {
            let Some(entry) = cache.pop_front() else {
                break;
            };
            used = used.saturating_sub(entry.bytes);
        }
        cache.push_back(MarkdownCacheEntry {
            index,
            source: source.to_owned(),
            rendered,
            bytes,
        });
    }

    pub(super) fn follow_output(&mut self, follow: bool) {
        self.paused = !follow;
        if let Some(state) = self.log.get() {
            state.set_follow_mode(if follow {
                gpui::FollowMode::Tail
            } else {
                gpui::FollowMode::Normal
            });
        }
    }
    pub(super) fn markdown(
        &self,
        index: usize,
        source: &str,
    ) -> Option<Arc<super::markdown::Reading>> {
        if let Some(rendered) = self.cached_markdown(index, source) {
            return Some(rendered);
        }
        let rendered = super::markdown::Reading::parse(source).map(Arc::new);
        self.store_markdown(index, source, rendered.clone());
        rendered
    }

    pub fn writable(&self) -> bool {
        !self.read_only && self.switching.is_none()
    }

    pub fn can_transfer(&self) -> bool {
        self.agent == Agent::Codex
            && self.id.is_some()
            && !self.busy
            && !self.connecting
            && self.switching.is_none()
            && !self.preparing
            && self.pending_steers.is_empty()
            && self.pending_queue.is_empty()
            && self.awaiting.is_none()
            && self.pending.is_none()
            && self.questions.is_empty()
            && self.queued.is_empty()
    }

    pub(super) fn begin_switch(&mut self, target: Switch) -> Result<bool> {
        ensure!(self.can_transfer(), "请等待当前操作结束后再切换");
        ensure!(target != Switch::Retry || self.read_only, "当前会话可写");
        let waiting = self.tx.is_some();
        self.released = self.read_only || !waiting;
        if waiting {
            if self.read_only {
                self.tx.take();
            } else {
                self.request(Request::Release)?;
            }
        }
        self.switching = Some(target);
        Ok(waiting)
    }
    pub fn revision_token(&self) -> Arc<AtomicBool> {
        let mut value = self.revision.lock().unwrap_or_else(|e| e.into_inner());
        value
            .get_or_insert_with(|| Arc::new(AtomicBool::new(true)))
            .clone()
    }
    pub fn has_draft(&self) -> bool {
        self.preparing
            || !self.images.is_empty()
            || !self.draft.is_empty()
            || !self.queued.is_empty()
    }
    pub fn submission(&self) -> Submission {
        let text = self.draft.trim().to_owned();
        let skills = self
            .selected_skills
            .iter()
            .filter(|s| super::composer::references_skill(&text, &s.name))
            .cloned()
            .collect();
        Submission {
            text,
            images: self.images.clone(),
            skills,
            model: self.model.clone(),
            ..Default::default()
        }
    }
    pub fn clear_draft(&mut self) {
        self.draft.clear();
        self.images.clear();
        self.selected_skills.clear();
    }
    pub fn enqueue(&mut self) -> Result<()> {
        ensure!(self.writable(), "会话只读，无法排队");
        if self.agent == Agent::Codex && self.busy && self.turn.is_some() {
            ensure!(!self.preparing, "请等待图片准备完成");
            let message = self.submission();
            self.request(Request::Queue(message))?;
            self.clear_draft();
            return Ok(());
        }
        ensure!(
            !self.preparing && self.queued.len() < 16,
            "请等待图片准备完成或清理队列"
        );
        let message = self.submission();
        message.validate()?;
        ensure!(
            self.queued
                .iter()
                .chain([&message])
                .flat_map(|q| &q.images)
                .map(|i| i.bytes.len())
                .sum::<usize>()
                <= 2 * IMAGE_BYTES,
            "队列图片总量超过 16 MiB"
        );
        self.queued.push_back(message);
        self.clear_draft();
        Ok(())
    }
    pub fn start_next(&mut self) -> Result<()> {
        let Some(message) = self.queued.front().cloned() else {
            return Ok(());
        };
        self.request(Request::Compose(message))?;
        self.queued.pop_front();
        Ok(())
    }
    pub fn resume(row: &History) -> Self {
        Self {
            id: Some(row.id.clone()),
            title: row.title.clone(),
            ..Default::default()
        }
    }
    pub fn connect(
        &mut self,
        path: PathBuf,
        exe: PathBuf,
        collaboration_policy: Option<CollaborationPolicy>,
    ) -> Result<Option<async_channel::Receiver<Event>>> {
        if self.tx.is_some() || self.switching.is_some() {
            return Ok(None);
        }
        let (tx, rx) = sync_channel(8);
        let (sink, events) = async_channel::bounded(32);
        let id = self.id.clone();
        let agent = self.agent;
        let mode = (self.read_only, self.visible.clone());
        std::thread::Builder::new()
            .name(format!("nullwave-{}", agent.title()))
            .spawn(move || {
                if let Err(e) = serve(
                    path,
                    exe,
                    id,
                    agent,
                    collaboration_policy,
                    rx,
                    &sink,
                    None,
                    mode,
                ) {
                    let _ = sink.send_blocking(Event::Error(e.to_string()));
                }
                let _ = sink.send_blocking(Event::Closed);
            })?;
        self.tx = Some(tx);
        self.connecting = true;
        Ok(Some(events))
    }
    pub fn request(&mut self, r: Request) -> Result<()> {
        ensure!(self.writable(), "会话只读，请先重试写入连接");
        let mut sent = None;
        let decided = matches!(r, Request::Decision(..));
        let stop = matches!(r, Request::Stop);
        let answered = matches!(r, Request::Answer(..));
        let skills = matches!(r, Request::Skills(_));
        let composer_rpc = matches!(r, Request::ComposerRpc { .. });
        match &r {
            Request::Release => ensure!(self.can_transfer(), "当前会话无法交接"),
            Request::Steer { message: p, .. } => {
                ensure!(self.agent == Agent::Codex, "仅 Codex 会话支持补充消息");
                ensure!(self.busy && self.turn.is_some(), "当前回合不可补充");
                p.validate()?;
            }
            Request::Queue(p) | Request::QueueWithId { message: p, .. } => {
                ensure!(
                    self.agent == Agent::Codex && self.busy && self.turn.is_some(),
                    "当前会话无法排队消息"
                );
                ensure!(
                    self.pending_queue.len() + self.server_queue.len() < 100,
                    "待办队列已满"
                );
                p.validate()?;
            }
            Request::QueueRemove(id) => ensure!(
                self.agent == Agent::Codex && self.server_queue.iter().any(|item| item.id == *id),
                "队列消息已失效"
            ),
            Request::QueueReorder(ids) => ensure!(
                self.agent == Agent::Codex
                    && ids.len() == self.server_queue.len()
                    && ids
                        .iter()
                        .all(|id| self.server_queue.iter().any(|item| &item.id == id)),
                "队列顺序已变化"
            ),
            Request::QueueStart(_) | Request::QueueList => {
                ensure!(self.agent == Agent::Codex, "仅 Codex 会话支持待办队列")
            }
            Request::Review => {
                ensure!(
                    self.agent == Agent::Codex && !self.busy,
                    "请选择空闲的 Codex 会话"
                );
                sent = Some("审查未提交的修改".to_owned());
            }
            Request::Send(t) | Request::Scheduled(t, ..) => {
                ensure!(
                    !self.busy
                        && !t.trim().is_empty()
                        && (!matches!(r, Request::Scheduled(..)) || t.len() <= 65536),
                    "会话忙碌或消息无效"
                );
                sent = Some(t.clone())
            }
            Request::Compose(p) => {
                ensure!(!self.busy, "会话忙碌");
                p.validate()?;
                sent = Some(p.preview());
            }
            Request::Answer(id, _) => ensure!(
                self.questions.front().is_some_and(|q| q.id == *id),
                "回答请求已失效"
            ),
            Request::Decision(id, _) => ensure!(
                self.pending.as_ref().is_some_and(|p| p.0 == *id),
                "审批请求已失效"
            ),
            Request::Stop => ensure!(self.busy && !self.stopping, "当前没有可中断的回合"),
            Request::Skills(_) | Request::ComposerRpc { .. } => {
                ensure!(self.agent == Agent::Codex, "仅 Codex 会话可用")
            }
        }
        let steer = match &r {
            Request::Steer { id, message } => Some((id.clone(), message.clone())),
            _ => None,
        };
        let queue = match &r {
            Request::Queue(message) => Some((Uuid::new_v4().to_string(), message.clone())),
            Request::QueueWithId { id, message } => Some((id.clone(), message.clone())),
            _ => None,
        };
        ensure!(
            steer
                .as_ref()
                .is_none_or(|_| self.pending_steers.len() < 16)
                && queue
                    .as_ref()
                    .is_none_or(|_| self.pending_queue.len() < 100),
            "待确认的补充消息过多"
        );
        let awaiting = if let Request::Compose(p) = &r {
            Some(p.clone())
        } else {
            None
        };
        let request = if let Some((id, message)) = &queue {
            Request::QueueWithId {
                id: id.clone(),
                message: message.clone(),
            }
        } else {
            r
        };
        self.tx
            .as_ref()
            .context("会话尚未连接")?
            .try_send(request)
            .map_err(|_| anyhow::anyhow!("会话连接已断开或繁忙"))?;
        if let Some((id, message)) = queue {
            self.pending_queue.insert(id, message);
            return Ok(());
        }
        if let Some((id, message)) = steer {
            self.pending_steers.push_back(PendingSteer {
                id,
                preview: message.preview(),
                image_count: message.images.len(),
                message,
                accepted: false,
            });
            return Ok(());
        }
        if let Some(text) = sent {
            if self.title.is_empty() {
                self.title = text.chars().take(48).collect();
            }
            self.begin_run();
            self.awaiting = awaiting;
            self.follow_output(true);
        }
        self.skills_pending |= skills;
        if composer_rpc && self.composer_responses.len() > 16 {
            self.composer_responses.clear();
        }
        self.stopping |= stop;
        if answered {
            self.questions.pop_front();
        }
        if decided {
            self.pending = None;
        }
        if answered || decided {
            self.update_status_wait();
        }
        Ok(())
    }
    fn begin_run(&mut self) {
        self.stopping = false;
        self.busy = true;
        self.started_at = Some(Instant::now());
        self.status = Default::default();
        self.run_version = self.run_version.saturating_add(1);
        self.interrupted = false;
        self.failed = false;
        self.completed = false;
        self.update_status_wait();
    }
    fn push(&mut self, role: String, value: String) {
        self.estimate = self.estimate.update(&value, false);
        self.history_bytes += ROW_COST + value.len();
        self.messages.push((role, value));
        self.trim_history(HISTORY_BUDGET);
    }
    fn trim_history(&mut self, budget: usize) {
        if self.history_bytes <= budget || self.messages.len() <= 1 {
            return;
        }
        // Make room in batches, avoiding one full reindex per incoming row.
        let mut n = 0;
        while self.history_bytes > budget - budget / 16 && n + 1 < self.messages.len() {
            self.history_bytes = self
                .history_bytes
                .saturating_sub(ROW_COST + self.messages[n].1.len());
            n += 1;
        }
        self.history_trimmed = true;
        self.text_selection.clear();
        self.messages.drain(..n);
        self.transcript.remove_prefix(n, self.log.get());
        self.markdown_cache.get_mut().clear();
        self.source_parts = std::mem::take(&mut self.source_parts)
            .into_iter()
            .filter_map(|(i, v)| Some((i.checked_sub(n)?, v)))
            .collect();
        self.work = std::mem::take(&mut self.work)
            .into_iter()
            .filter_map(|(i, v)| Some((i.checked_sub(n)?, v)))
            .collect();
        self.expanded = self
            .expanded
            .iter()
            .filter_map(|i| i.checked_sub(n))
            .collect();
    }
    pub fn handle(&mut self, event: Event) {
        let refresh_tail = matches!(event, Event::Append(_) | Event::Sources(_));
        let wait_changed = matches!(
            event,
            Event::Input(_) | Event::Approval(..) | Event::ApprovalCancelled | Event::Resolved(_)
        );
        if !matches!(
            event,
            Event::Append(_)
                | Event::StatusHeader(_)
                | Event::Turn(_)
                | Event::WorkOutput { .. }
                | Event::Usage(..)
                | Event::ContextWindow(_)
                | Event::Model(..)
                | Event::Skills(_)
                | Event::ComposerRpc(..)
                | Event::Settings(_)
                | Event::RoomChanged
        ) {
            self.stream_open = false;
        }
        if matches!(
            event,
            Event::Error(_) | Event::Closed | Event::Done | Event::Cancelled | Event::ReadOnly(_)
        ) {
            self.pending_user_echo = None;
            let failed = matches!(event, Event::Error(_));
            let interrupted =
                matches!(event, Event::Cancelled | Event::Closed | Event::ReadOnly(_))
                    || (self.stopping && !failed);
            self.finish_work(failed, interrupted);
            self.started_at = None;
            self.status = Default::default();
            self.questions.clear();
            if !matches!(event, Event::Closed) {
                self.interrupted = !failed && (self.stopping || matches!(event, Event::Cancelled))
            }
            self.stopping = false;
            if let Some(p) = self.awaiting.take() {
                if self.draft.is_empty() && self.images.is_empty() {
                    self.draft = p.text;
                    self.images = p.images;
                    self.selected_skills = p.skills;
                } else {
                    self.queued.push_front(p)
                }
            }
        }
        if matches!(event, Event::Error(_) | Event::Closed) {
            let pending = std::mem::take(&mut self.pending_queue);
            for (_, message) in pending {
                self.restore_submission(message);
            }
            let steers = std::mem::take(&mut self.pending_steers);
            for pending in steers {
                self.restore_submission(pending.message);
            }
        }
        match event {
            Event::Turn(id) => {
                // A server-queued turn can start without a local Send.
                if !self.busy && self.writable() {
                    self.begin_run();
                }
                self.turn = Some(id);
            }
            Event::StatusHeader(header) => {
                if self.busy && self.turn.is_some() {
                    self.status.header = Some(header);
                }
            }
            Event::Released => self.released = true,
            Event::ReadOnly(problem) => {
                self.read_only = true;
                self.connecting = false;
                self.busy = false;
                self.skills_pending = false;
                self.read_error = problem;
            }
            Event::Snapshot(events) => {
                if !self.read_only || self.switching.is_some() {
                    return;
                }
                let disclosures = self.expanded_work();
                let previous = std::mem::take(&mut self.messages);
                let previous_log = std::mem::take(&mut self.log);
                let mut previous_transcript = std::mem::take(&mut self.transcript);
                self.history_bytes = 0;
                self.history_trimmed = false;
                self.source_parts.clear();
                self.expanded.clear();
                self.work.clear();
                self.estimate = Default::default();
                for event in events {
                    match event {
                        Event::Text(role, text) => self.push(role, text),
                        Event::Work(item) => self.record_operation(item),
                        Event::Sources(parts) => self.keep_parts(parts),
                        _ => {}
                    }
                }
                self.restore_expanded_work(&disclosures);
                // Keep the virtual row map and parsed documents of unchanged replies.
                // Rebuilding it from raw slices moves a paused reader on every poll.
                if !self.messages.starts_with(&previous) {
                    self.text_selection.clear();
                }
                previous_transcript.retain_unchanged(&previous, &self.messages, &self.source_parts);
                self.transcript = previous_transcript;
                self.log = previous_log;
                self.markdown_cache.get_mut().retain(|e| {
                    self.messages
                        .get(e.index)
                        .is_some_and(|(_, text)| *text == e.source)
                });
                if let Some(list) = self.log.get() {
                    let following = list.is_following_tail();
                    self.transcript_list();
                    list.remeasure();
                    if following {
                        list.set_follow_mode(gpui::FollowMode::Tail);
                    }
                }
            }
            Event::Ready(id) => {
                self.read_only = false;
                self.read_error = None;
                self.connecting = false;
                self.failed = false;
                if self.id.as_deref() == Some(&id) && self.agent == Agent::Codex {
                    self.messages.clear();
                    self.history_bytes = 0;
                    self.history_trimmed = false;
                    self.clear_markdown();
                    self.log.take();
                    self.transcript = Default::default();
                    self.estimate = Default::default();
                    self.source_parts.clear();
                    self.expanded.clear();
                    self.work.clear();
                }
                self.id = Some(id);
                if self.agent == Agent::Codex
                    && self.tx.is_some()
                    && let Err(error) = self.request(Request::QueueList)
                {
                    self.push("错误".into(), error.to_string());
                }
            }
            Event::Model(model, effort) => {
                self.reported_model = model;
                self.effort = effort;
            }
            Event::Settings(settings) => {
                if let Some(model) = settings["model"].as_str() {
                    self.model = Some(model.to_owned());
                    self.reported_model = Some(model.to_owned());
                }
                if let Some(provider) = settings["modelProvider"].as_str() {
                    self.model_provider = Some(provider.to_owned());
                }
                if let Some(effort) = settings["effort"].as_str() {
                    self.effort = Some(effort.to_owned());
                }
                if let Some(permissions) = settings["permissions"].as_str() {
                    self.permissions = Some(permissions.to_owned());
                } else if let Some(profile) = settings["activePermissionProfile"]["id"].as_str() {
                    self.permissions = Some(profile.to_owned());
                }
                if let Some(mode) = settings.get("collaborationMode") {
                    self.collaboration_mode = Some(mode.clone());
                }
            }
            Event::ContextWindow(value) => self.context_window = Some(value),
            Event::Sources(parts) => {
                if self.messages.last().is_some_and(|(role, _)| role == "你") {
                    self.keep_parts(parts);
                }
            }
            Event::Skills(list) => {
                self.skills_pending = false;
                self.skills = Some(list)
            }
            Event::ComposerRpc(token, result) => {
                self.composer_responses.insert(token, result);
                if self.composer_responses.len() > 16 {
                    if let Some(key) = self.composer_responses.keys().next().cloned() {
                        self.composer_responses.remove(&key);
                    }
                }
            }
            Event::Input(q) => self.questions.push_back(q),
            Event::Resolved(id) => {
                self.questions.retain(|q| q.id != id);
                if self.pending.as_ref().is_some_and(|p| p.0 == id) {
                    self.pending = None;
                }
            }
            Event::StreamEnd => {}
            Event::SteerAccepted(id) => {
                if let Some(pending) = self.pending_steers.iter_mut().find(|item| item.id == id) {
                    pending.accepted = true;
                }
            }
            Event::SteerFailed(id, message, error) => {
                self.pending_steers.retain(|item| item.id != id);
                let folded = error.to_ascii_lowercase();
                let can_retry_after_turn = [
                    "cannot steer",
                    "not steerable",
                    "no active turn to steer",
                    "expected active turn id",
                ]
                .iter()
                .any(|needle| folded.contains(needle));
                if can_retry_after_turn {
                    self.queued.push_front(message);
                    self.retry_steer = true;
                    if !self.busy {
                        if let Err(problem) = self.start_next() {
                            self.push("错误".into(), problem.to_string());
                        } else {
                            self.retry_steer = false;
                        }
                    }
                } else {
                    self.restore_submission(message);
                    self.push("错误".into(), error);
                }
            }
            Event::QueueAdded(id, item) => {
                self.pending_queue.remove(&id);
                self.server_queue.retain(|old| old.id != item.id);
                self.server_queue.push(item);
            }
            Event::QueueFailed(id, message, error) => {
                self.pending_queue.remove(&id);
                self.restore_submission(message);
                self.push("错误".into(), error);
            }
            Event::QueueChanged(items) => {
                let confirmed = items
                    .iter()
                    .map(|item| item.client_id.clone())
                    .collect::<std::collections::HashSet<_>>();
                self.pending_queue.retain(|id, _| !confirmed.contains(id));
                self.server_queue = items;
            }
            Event::QueueError(error) => self.push("错误".into(), error),
            Event::Work(item) => self.record_operation(item),
            Event::WorkOutput {
                turn,
                id,
                text,
                progress,
            } => self.append_output(&turn, &id, &text, progress),
            Event::Started(t) => {
                self.pending_user_echo = (self.agent == Agent::Codex).then(|| t.clone());
                self.push("你".into(), t);
                if let Some(p) = self.awaiting.take() {
                    self.keep_attachments(p);
                }
            }
            Event::Text(role, text) => {
                if role == "你"
                    && self
                        .pending_user_echo
                        .take()
                        .is_some_and(|pending| started_prompt_matches(&pending, &text))
                {
                    return;
                }
                if role != "你" {
                    self.pending_user_echo = None;
                }
                let pending = if role == "你"
                    && let Some(index) = self.pending_steers.iter().position(|item| {
                        item.accepted
                            && (item.preview == text
                                || (!item.message.text.is_empty()
                                    && text.ends_with(&item.message.text)))
                    }) {
                    self.pending_steers.remove(index)
                } else {
                    None
                };
                self.push(role, text);
                if let Some(pending) = pending {
                    self.keep_attachments(pending.message);
                }
            }
            Event::Append(text) => {
                if let Some((role, old)) = self.messages.last_mut()
                    && role == "Codex"
                    && self.stream_open
                {
                    self.estimate = self.estimate.update(&text, true);
                    self.history_bytes += text.len();
                    old.push_str(&text);
                    self.trim_history(HISTORY_BUDGET);
                    self.transcript.invalidate(self.messages.len() - 1);
                } else {
                    self.push("Codex".into(), text)
                }
                self.stream_open = true;
            }
            Event::RoomChanged => {}
            Event::ApprovalCancelled => self.pending = None,
            Event::Approval(id, msg) => self.pending = Some((id, msg)),
            Event::Usage(n, sample) => {
                if let Some(sample) = sample
                    && n != self.tokens
                {
                    if self.live_usage.len() >= 512 {
                        self.live_usage.remove(0);
                    }
                    self.live_usage.push((n, sample));
                }
                self.tokens = n;
            }
            Event::Error(e) => {
                if self.read_only {
                    self.read_error = Some(e);
                    return;
                }
                self.turn = None;
                self.failed = true;
                self.completed = false;
                self.push("错误".into(), e);
                self.busy = false;
                self.pending = None;
            }
            Event::Done | Event::Cancelled => {
                self.turn = None;
                self.completed = !self.interrupted && !self.failed && matches!(event, Event::Done);
                self.busy = false;
                self.pending = None;
                if (self.retry_steer || !self.interrupted)
                    && !self.queued.is_empty()
                    && let Err(e) = self.start_next()
                {
                    self.push("错误".into(), e.to_string());
                }
                self.retry_steer = false;
            }
            Event::Closed => {
                self.turn = None;
                self.connecting = false;
                self.skills_pending = false;
                self.composer_responses.clear();
                self.tx = None;
                self.busy = false;
                self.pending = None;
            }
        }
        if wait_changed {
            self.update_status_wait();
        }
        if refresh_tail && let Some(index) = self.messages.len().checked_sub(1) {
            self.remeasure_message(index);
        }
    }
    fn restore_submission(&mut self, message: Submission) {
        if self.draft.is_empty() && self.images.is_empty() {
            self.draft = message.text;
            self.images = message.images;
            self.selected_skills = message.skills;
        } else {
            self.queued.push_front(message);
        }
    }
}
fn started_prompt_matches(preview: &str, echoed: &str) -> bool {
    if preview == echoed {
        return true;
    }
    preview
        .strip_prefix('[')
        .and_then(|value| value.split_once(" 张图片] "))
        .is_some_and(|(_, text)| text == echoed)
}
fn emit(tx: &async_channel::Sender<Event>, e: Event) -> Result<()> {
    tx.send_blocking(e)
        .map_err(|_| anyhow::anyhow!("会话已关闭"))
}
// Limit the backlog of other requests, not the size of a single JSON line.
const WRITE_BACKLOG: usize = 72 * 1024 * 1024;
fn queue(out: &mut Vec<u8>, msg: Value) -> Result<()> {
    ensure!(out.len() < WRITE_BACKLOG, "请求队列过大");
    serde_json::to_writer(&mut *out, &msg)?;
    out.push(b'\n');
    Ok(())
}
fn rpc(out: &mut Vec<u8>, id: u64, method: &str, params: Value) -> Result<()> {
    queue(out, json!({"id":id,"method":method,"params":params}))
}
fn permission_mode() -> String {
    store::string("nullwave.agents.permissionMode").unwrap_or_else(|| "toolDefault".into())
}
fn sandbox_policy(mode: &str) -> Option<(&'static str, Value)> {
    match mode {
        "workspace" => Some((
            "on-request",
            json!({"type":"workspaceWrite","writableRoots":[],"networkAccess":false,"excludeTmpdirEnvVar":false,"excludeSlashTmp":false}),
        )),
        "unrestricted" => Some(("never", json!({"type":"dangerFullAccess"}))),
        _ => None,
    }
}
fn is_missing_rollout_error(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("no rollout found")
        || message.contains("rollout not found")
        || message.contains("no rollout")
}
fn restored_prompt(
    mut text: String,
    parts: super::inspector::Parts,
    unavailable: bool,
    tx: &async_channel::Sender<Event>,
) -> Result<()> {
    if unavailable {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("图片不可用");
    }
    let count = parts.images.len() + parts.local_images.len();
    if count > 0 {
        text = format!("[{count} 张图片] {text}");
    }
    if !text.is_empty() || !parts.paths.is_empty() {
        emit(tx, Event::Text("你".into(), text))?;
        if count > 0 || !parts.paths.is_empty() {
            emit(tx, Event::Sources(parts))?;
        }
    }
    Ok(())
}

#[test]
fn image_only_history_preserves_the_message_and_original_data() -> Result<()> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(768, 64).write_to(&mut png, image::ImageFormat::Png)?;
    let bytes = png.into_inner();
    let url = format!("data:image/png;base64,{}", STANDARD.encode(&bytes));
    let (tx, rx) = async_channel::bounded(8);
    transcript(
        &json!({"type":"userMessage","content":[{"type":"image","url":url}]}),
        &tx,
    )?;
    transcript(
        &json!({"type":"userMessage","content":[{"type":"input_image","image_url":"https://example.org/a.png"}]}),
        &tx,
    )?;
    let mut chat = Chat::default();
    while let Ok(e) = rx.try_recv() {
        chat.handle(e);
    }
    assert_eq!(chat.messages.len(), 2);
    assert!(chat.messages[1].1.contains("1 张图片"));
    assert_eq!(&*chat.source_parts[&0].images[0].bytes, &bytes);
    assert_eq!(
        &*chat.source_parts[&1].local_images[0],
        "https://example.org/a.png"
    );
    let mut parts = super::inspector::Parts::default();
    assert!(parts.restore_image(&json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":STANDARD.encode(&bytes)}})));
    assert!(!parts.restore_image(&json!({"type":"image","url":"data:image/png;base64,!"})));
    assert!(!parts.restore_image(&json!({"type":"image","url":url.replace("png","jpeg")})));
    Ok(())
}

#[cfg(test)]
fn transcript(item: &Value, tx: &async_channel::Sender<Event>) -> Result<()> {
    transcript_item(item, "", false, tx)
}
fn transcript_item(
    item: &Value,
    turn: &str,
    started: bool,
    tx: &async_channel::Sender<Event>,
) -> Result<()> {
    if let Some(op) = Operation::parse(item, turn, started) {
        return emit(tx, Event::Work(op));
    }
    match item["type"].as_str() {
        Some("userMessage") => {
            let mut parts = super::inspector::Parts::default();
            let mut text = String::new();
            let mut unavailable = false;
            for part in item["content"].as_array().into_iter().flatten().take(128) {
                if let Some(s) = part["text"].as_str() {
                    text.push_str(s);
                }
                if matches!(
                    part["type"].as_str(),
                    Some("file" | "input_file" | "mention" | "skill" | "localImage")
                ) && let Some(path) = part["path"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains("://"))
                    && parts.paths.len() < 32
                {
                    parts.paths.push(path.to_owned());
                }
                if part["type"] == "localImage"
                    && let Some(path) = part["path"]
                        .as_str()
                        .filter(|x| !x.is_empty() && x.len() <= 8192)
                    && parts.local_images.len() < 8
                {
                    parts.local_images.push(Arc::from(path));
                }
                if matches!(
                    part["type"].as_str(),
                    Some("image" | "input_image" | "inputImage")
                ) {
                    unavailable |= !parts.restore_image(part);
                }
            }
            restored_prompt(text, parts, unavailable, tx)?;
        }
        Some("exitedReviewMode") => emit(
            tx,
            Event::Text(
                "Codex".into(),
                item["review"].as_str().unwrap_or("审查已完成。").into(),
            ),
        )?,
        Some("agentMessage") => emit(
            tx,
            Event::Text(
                "Codex".into(),
                item["text"].as_str().unwrap_or_default().into(),
            ),
        )?,
        _ => {}
    }
    Ok(())
}
#[derive(Default)]
struct Protocol {
    visible: Arc<AtomicBool>,
    reader: Option<follow::Reader>,
    start_read_only: bool,
    releasing: Option<Instant>,
    released: bool,
    tools: collaboration::Tools,
    thread: Option<String>,
    turn: Option<String>,
    finished: std::collections::VecDeque<String>,
    inputs: Vec<Value>,
    streaming: bool,
    summary: status::Summary,
    model: Option<String>,
    approval: Option<Value>,
    request_id: u64,
    interrupt: bool,
    steers: std::collections::HashMap<u64, (String, Submission)>,
    queue_rpcs: std::collections::HashMap<u64, QueueRpc>,
    composer_rpcs: std::collections::HashMap<String, ComposerRpc>,
    seen_user_items: std::collections::HashSet<String>,
    seen_file_changes: std::collections::HashMap<(String, String), u64>,
    seen_file_change_order: std::collections::VecDeque<(String, String)>,
    collaboration_policy: Option<CollaborationPolicy>,
}
struct ComposerRpc {
    method: String,
    params: Value,
    pages: Vec<Value>,
    cursors: std::collections::HashSet<String>,
}

fn file_change_fingerprint(item: &Value, started: bool) -> u64 {
    fn hash_value(value: &Value, hasher: &mut impl Hasher) {
        match value {
            Value::Null => 0u8.hash(hasher),
            Value::Bool(value) => {
                1u8.hash(hasher);
                value.hash(hasher);
            }
            Value::Number(value) => {
                2u8.hash(hasher);
                if let Some(value) = value.as_i64() {
                    0u8.hash(hasher);
                    value.hash(hasher);
                } else if let Some(value) = value.as_u64() {
                    1u8.hash(hasher);
                    value.hash(hasher);
                } else if let Some(value) = value.as_f64() {
                    2u8.hash(hasher);
                    value.to_bits().hash(hasher);
                }
            }
            Value::String(value) => {
                3u8.hash(hasher);
                value.hash(hasher);
            }
            Value::Array(values) => {
                4u8.hash(hasher);
                values.len().hash(hasher);
                for value in values {
                    hash_value(value, hasher);
                }
            }
            Value::Object(values) => {
                5u8.hash(hasher);
                values.len().hash(hasher);
                for (key, value) in values {
                    key.hash(hasher);
                    hash_value(value, hasher);
                }
            }
        }
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    started.hash(&mut hasher);
    for field in ["status", "success", "exitCode", "durationMs"] {
        hash_value(&item[field], &mut hasher);
    }
    if let Some(changes) = item["changes"].as_array() {
        changes.len().min(512).hash(&mut hasher);
        for change in changes.iter().take(512) {
            for field in ["path", "kind", "diff", "changeType"] {
                hash_value(&change[field], &mut hasher);
            }
        }
    }
    hasher.finish()
}

impl Protocol {
    fn should_process_work_item(&mut self, item: &Value, turn: &str, started: bool) -> bool {
        if item["type"] != "fileChange" && item["type"] != "file_change" {
            return true;
        }
        if turn.is_empty() {
            return true;
        }
        let Some(id) = item["id"].as_str().filter(|id| !id.is_empty()) else {
            return true;
        };

        let key = (turn.to_owned(), id.to_owned());
        let fingerprint = file_change_fingerprint(item, started);
        if self.seen_file_changes.get(&key) == Some(&fingerprint) {
            return false;
        }
        if !self.seen_file_changes.contains_key(&key) {
            self.seen_file_change_order.push_back(key.clone());
            if self.seen_file_change_order.len() > 2048
                && let Some(oldest) = self.seen_file_change_order.pop_front()
            {
                self.seen_file_changes.remove(&oldest);
            }
        }
        self.seen_file_changes.insert(key, fingerprint);
        true
    }

    fn receive(
        &mut self,
        msg: Value,
        root: &std::path::Path,
        resume: Option<&str>,
        out: &mut Vec<u8>,
        tx: &async_channel::Sender<Event>,
    ) -> Result<()> {
        if let Some(reader) = &mut self.reader {
            return reader.receive(msg, root, out, tx);
        }
        if self.releasing.is_some() {
            if msg["id"] == "release" && msg["method"].is_null() {
                ensure!(
                    msg["error"].is_null()
                        && matches!(
                            msg["result"]["status"].as_str(),
                            Some("unsubscribed" | "notLoaded" | "notSubscribed")
                        ),
                    "Codex 未确认释放此会话"
                );
                self.released = true;
                emit(tx, Event::Released)?;
            }
            return Ok(());
        }
        let Some(method) = msg["method"].as_str() else {
            let id = msg["id"].as_u64();
            let result = &msg["result"];
            if let Some(token) = msg["id"]
                .as_str()
                .filter(|token| self.composer_rpcs.contains_key(*token))
            {
                let token = token.to_owned();
                let Some(mut request) = self.composer_rpcs.remove(&token) else {
                    return Ok(());
                };
                if let Some(problem) = msg["error"]["message"].as_str() {
                    return emit(tx, Event::ComposerRpc(token, Err(problem.into())));
                }
                request.pages.push(result.clone());
                if let Some(cursor) = result["nextCursor"].as_str()
                    && request.cursors.insert(cursor.to_owned())
                {
                    let mut params = request.params.clone();
                    params["cursor"] = json!(cursor);
                    let method = request.method.clone();
                    self.composer_rpcs.insert(token.clone(), request);
                    return queue(out, json!({"id":token,"method":method,"params":params}));
                }
                return emit(tx, Event::ComposerRpc(token, Ok(request.pages)));
            }
            // Discovery never completes or fails the active turn.
            match msg["id"].as_str() {
                Some("skills") => return emit(tx, Event::Skills(Skill::list(result, root))),
                _ => {}
            }
            if let Some(err) = msg["error"]["message"].as_str() {
                if let Some(id) = msg["id"].as_u64()
                    && let Some((client_id, message)) = self.steers.remove(&id)
                {
                    return emit(tx, Event::SteerFailed(client_id, message, err.into()));
                }
                if let Some(id) = msg["id"].as_u64()
                    && let Some(request) = self.queue_rpcs.remove(&id)
                {
                    return match request {
                        QueueRpc::Add(client_id, message) => {
                            emit(tx, Event::QueueFailed(client_id, message, err.into()))
                        }
                        QueueRpc::List | QueueRpc::Update => {
                            emit(tx, Event::QueueError(err.into()))
                        }
                    };
                }
                if id == Some(2)
                    && self.collaboration_policy.is_none()
                    && let Some(thread) = resume
                    && err
                        .to_ascii_lowercase()
                        .contains("already has an active writer")
                {
                    self.reader = Some(follow::Reader::new(thread.into(), self.visible.clone()));
                    return emit(tx, Event::ReadOnly(None));
                }
                if id == Some(2) && resume.is_some() && is_missing_rollout_error(err) {
                    self.released = true;
                    return emit(
                        tx,
                        Event::ReadOnly(Some(
                            "本机没有该会话的 Codex 记录，无法恢复历史。请同步原机器的 Codex 数据目录（默认 ~/.codex）后重试，或新建 Codex 会话。"
                                .into(),
                        )),
                    );
                }
                if matches!(id, Some(1 | 2)) {
                    anyhow::bail!("{err}")
                }
                emit(tx, Event::Error(err.into()))?;
                return Ok(());
            }
            match id {
                Some(id) if self.queue_rpcs.contains_key(&id) => {
                    match self.queue_rpcs.remove(&id).unwrap() {
                        QueueRpc::Add(client_id, _) => {
                            if let Some(item) = queue_item(&result["queuedSubmission"]) {
                                emit(tx, Event::QueueAdded(client_id, item))?;
                            } else {
                                let update_id = self.request_id + 1;
                                self.request_id += 2;
                                self.queue_rpcs.insert(update_id, QueueRpc::List);
                                rpc(
                                    out,
                                    update_id,
                                    "thread/queue/list",
                                    json!({"threadId": self.thread, "limit": 100}),
                                )?;
                            }
                        }
                        QueueRpc::List => {
                            let items = result["data"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(queue_item)
                                .take(100)
                                .collect();
                            emit(tx, Event::QueueChanged(items))?;
                        }
                        QueueRpc::Update => {
                            let request_id = self.request_id + 1;
                            self.request_id += 2;
                            self.queue_rpcs.insert(request_id, QueueRpc::List);
                            rpc(
                                out,
                                request_id,
                                "thread/queue/list",
                                json!({"threadId": self.thread, "limit": 100}),
                            )?;
                        }
                    }
                }
                Some(id) if self.steers.contains_key(&id) => {
                    if let Some((client_id, _)) = self.steers.get(&id) {
                        emit(tx, Event::SteerAccepted(client_id.clone()))?;
                    }
                }
                Some(1) => {
                    queue(out, json!({"method":"initialized","params":{}}))?;
                    if self.start_read_only {
                        let thread = resume.context("缺少要跟随的会话")?;
                        self.reader =
                            Some(follow::Reader::new(thread.into(), self.visible.clone()));
                        return emit(tx, Event::ReadOnly(None));
                    }
                    let mut params = json!({"cwd":root});
                    if let Some(policy) = &self.collaboration_policy {
                        if resume.is_none() {
                            params["dynamicTools"] = collaboration::definitions();
                        }
                        let requires_write_approval = matches!(
                            policy.file_write_mode.as_str(),
                            "approval" | "needs_approval" | "deny"
                        );
                        params["approvalPolicy"] = json!("on-request");
                        params["sandbox"] = json!(if policy.workspace_mode == "read_only"
                            || requires_write_approval
                        {
                            "read-only"
                        } else {
                            "workspace-write"
                        });
                    } else if let Some((approval, sandbox)) = sandbox_policy(&permission_mode()) {
                        params["approvalPolicy"] = json!(approval);
                        params["sandbox"] = json!(if sandbox["type"] == "dangerFullAccess" {
                            "danger-full-access"
                        } else {
                            "workspace-write"
                        });
                    }
                    if let Some(id) = resume {
                        params["threadId"] = json!(id);
                    }
                    rpc(
                        out,
                        2,
                        if resume.is_some() {
                            "thread/resume"
                        } else {
                            "thread/start"
                        },
                        params,
                    )?;
                }
                Some(2) => {
                    let thread = &result["thread"];
                    let id = thread["id"].as_str().context("缺少会话标识")?;
                    ensure!(resume.is_none_or(|key| key == id), "返回的会话与请求不符");
                    if let Some(cwd) = thread["cwd"].as_str() {
                        ensure!(std::path::Path::new(cwd) == root, "会话目录不匹配");
                    }
                    if let Some(policy) = &self.collaboration_policy
                        && resume.is_none()
                    {
                        store::collaboration_attach_run_session(
                            &policy.data,
                            &policy.project,
                            &policy.run_id,
                            id,
                            &policy.agent_id,
                        )?;
                    }
                    self.model = result["model"]
                        .as_str()
                        .or_else(|| thread["model"].as_str())
                        .map(str::to_owned);
                    self.thread = Some(id.into());
                    emit(tx, Event::Ready(id.into()))?;
                    let effort = result["reasoningEffort"].as_str().map(str::to_owned);
                    if self.model.is_some() || effort.is_some() {
                        emit(tx, Event::Model(self.model.clone(), effort))?;
                    }
                    for turn in thread["turns"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .rev()
                        .take(follow::MAX_TURNS)
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                    {
                        for item in turn["items"].as_array().into_iter().flatten() {
                            let turn_id = turn["id"].as_str().unwrap_or_default();
                            if self.should_process_work_item(item, turn_id, false) {
                                transcript_item(item, turn_id, false, tx)?;
                            }
                        }
                    }
                }
                Some(n) if n == self.request_id => {
                    if let Some(id) = result["turn"]["id"].as_str()
                        && self.turn.is_none()
                        && !self.finished.iter().any(|finished| finished == id)
                    {
                        self.turn = Some(id.into());
                        emit(tx, Event::Turn(id.into()))?;
                    }
                }
                _ => {}
            }
            return Ok(());
        };
        let p = &msg["params"];
        let id = &msg["id"];
        if let Some(thread) = p["threadId"].as_str()
            && self.thread.as_deref() != Some(thread)
        {
            if !id.is_null() {
                queue(
                    out,
                    json!({"id":id,"error":{"code":-32602,"message":"Unknown thread"}}),
                )?;
            }
            return Ok(());
        }
        if let Some(turn) = p["turnId"].as_str().or_else(|| p["turn"]["id"].as_str())
            && (self.finished.iter().any(|t| t == turn)
                || self.turn.as_deref().is_some_and(|t| t != turn))
        {
            if !id.is_null() {
                queue(
                    out,
                    json!({"id":id,"error":{"code":-32602,"message":"Unknown turn"}}),
                )?
            }
            return Ok(());
        }
        if !id.is_null() {
            if method == "item/tool/requestUserInput" {
                if self.thread.is_some()
                    && p["threadId"].as_str() == self.thread.as_deref()
                    && self.inputs.len() < 8
                    && !self.inputs.contains(id)
                    && let Some(q) = Questions::parse(id, p)
                {
                    self.inputs.push(id.clone());
                    return emit(tx, Event::Input(q));
                }
                return queue(
                    out,
                    json!({"id":id,"error":{"code":-32602,"message":"Invalid user input request"}}),
                );
            }
            if method == "item/tool/call"
                || (self.collaboration_policy.is_some()
                    && matches!(
                        method,
                        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
                    ))
            {
                return self.handle_tool(method, id, p, out, tx);
            }
            if matches!(
                method,
                "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
            ) && self.approval.is_none()
                && self.thread.is_some()
                && p["threadId"].as_str() == self.thread.as_deref()
            {
                self.approval = Some(id.clone());
                let question = if method.contains("commandExecution") {
                    "允许执行命令？"
                } else {
                    "允许修改文件？"
                };
                let mut details = vec![question];
                for key in ["command", "cwd", "reason", "grantRoot", "environmentId"] {
                    if let Some(value) = p[key].as_str() {
                        details.push(value)
                    }
                }
                let detail = if details.len() == 1 {
                    format!("{question}\n{p}")
                } else {
                    details.join("\n")
                };
                emit(tx, Event::Approval(id.clone(), detail))?;
            } else {
                queue(
                    out,
                    json!({"id":id,"error":{"code":-32601,"message":"Unsupported request"}}),
                )?;
            }
            return Ok(());
        }
        match method {
            "thread/queue/changed" if self.collaboration_policy.is_none() => {
                let request_id = self.request_id + 1;
                self.request_id += 2;
                self.queue_rpcs.insert(request_id, QueueRpc::List);
                rpc(
                    out,
                    request_id,
                    "thread/queue/list",
                    json!({"threadId": self.thread, "limit": 100}),
                )?;
            }
            "serverRequest/resolved" => {
                let id = &p["requestId"];
                self.inputs.retain(|i| i != id);
                if self.approval.as_ref() == Some(id) {
                    self.approval = None
                }
                emit(tx, Event::Resolved(id.clone()))?;
            }
            "turn/started"
                if self.turn.is_none() && p["threadId"].as_str() == self.thread.as_deref() =>
            {
                if let Some(id) = p["turn"]["id"].as_str() {
                    self.turn = Some(id.to_owned());
                    emit(tx, Event::Turn(id.to_owned()))?;
                }
            }
            "item/commandExecution/outputDelta" | "item/mcpToolCall/progress" => {
                let progress = method.ends_with("/progress");
                if let (Some(turn), Some(id), Some(text)) = (
                    p["turnId"].as_str(),
                    p["itemId"].as_str(),
                    p[if progress { "message" } else { "delta" }].as_str(),
                ) && !id.is_empty()
                    && id.len() <= 256
                    && turn.len() <= 256
                    && !text.is_empty()
                {
                    emit(
                        tx,
                        Event::WorkOutput {
                            turn: turn.into(),
                            id: id.into(),
                            text: text[text.ceil_char_boundary(text.len().saturating_sub(65536))..]
                                .into(),
                            progress,
                        },
                    )?;
                }
            }
            "item/fileChange/patchUpdated" => {
                if let Some(op) = Operation::patch(p) {
                    emit(tx, Event::Work(op))?;
                }
            }
            "item/reasoning/summaryTextDelta"
                if self.turn.is_some() && self.turn.as_deref() == p["turnId"].as_str() =>
            {
                if let Some(header) = self.summary.delta(p) {
                    emit(tx, Event::StatusHeader(header))?;
                }
            }
            "item/agentMessage/delta" => {
                self.streaming = true;
                emit(
                    tx,
                    Event::Append(p["delta"].as_str().unwrap_or_default().into()),
                )?
            }
            "item/started" | "item/completed" => {
                let item = &p["item"];
                let turn = p["turnId"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| self.turn.clone())
                    .unwrap_or_default();
                if item["type"] == "reasoning" {
                    if method == "item/completed"
                        && self.turn.as_deref() == Some(&turn)
                        && let Some(header) = self.summary.complete(item)
                    {
                        emit(tx, Event::StatusHeader(header))?;
                    }
                } else if item["type"] == "userMessage" {
                    if let Some(item_id) = item["id"].as_str()
                        && self.seen_user_items.insert(item_id.to_owned())
                    {
                        if let Some(client_id) = item["clientId"]
                            .as_str()
                            .or_else(|| item["clientUserMessageId"].as_str())
                            && let Some(request_id) =
                                self.steers.iter().find_map(|(request_id, (id, _))| {
                                    (id == client_id).then_some(*request_id)
                                })
                            && let Some((id, _)) = self.steers.remove(&request_id)
                        {
                            emit(tx, Event::SteerAccepted(id))?;
                        }
                        if let Some(client_id) = item["clientId"]
                            .as_str()
                            .or_else(|| item["clientUserMessageId"].as_str())
                        {
                            self.steers.retain(|_, (id, _)| id != client_id);
                        }
                        transcript_item(item, &turn, false, tx)?;
                    }
                } else if method == "item/completed" && item["type"] == "agentMessage" {
                    if !self.streaming {
                        transcript_item(item, &turn, false, tx)?
                    }
                    self.streaming = false;
                    emit(tx, Event::StreamEnd)?;
                } else if item["type"] == "exitedReviewMode" {
                    if method == "item/completed" {
                        transcript_item(item, &turn, false, tx)?;
                    }
                } else if self.should_process_work_item(item, &turn, method == "item/started") {
                    if let Some(op) = Operation::parse(item, &turn, method == "item/started") {
                        emit(tx, Event::Work(op))?;
                    }
                }
            }
            "model/rerouted" => {
                if let Some(model) = p["toModel"].as_str() {
                    self.model = Some(model.into());
                }
            }
            "thread/settings/updated" => {
                if p["threadSettings"].is_object() {
                    emit(tx, Event::Settings(p["threadSettings"].clone()))?;
                }
            }
            "thread/tokenUsage/updated" => {
                if let Some(capacity) = p["tokenUsage"]["modelContextWindow"]
                    .as_u64()
                    .filter(|n| *n > 0)
                {
                    emit(tx, Event::ContextWindow(capacity))?;
                }
                if let Some(n) = p["tokenUsage"]["total"]["totalTokens"].as_u64() {
                    let last = &p["tokenUsage"]["last"];
                    let count = |key: &str| last[key].as_i64().filter(|v| *v >= 0);
                    let sample = count("totalTokens").filter(|&v| v > 0).map(|total| {
                        store::RolloutUsageSample {
                            date: jiff::Timestamp::now().as_second() as f64,
                            model: self.model.clone().unwrap_or_else(|| "未标记模型".into()),
                            total,
                            input: count("inputTokens"),
                            cached: count("cachedInputTokens"),
                            written: count("cacheWriteInputTokens"),
                            output: count("outputTokens"),
                        }
                    });
                    emit(tx, Event::Usage(n, sample))?
                }
            }
            "turn/completed" => {
                if self.turn.is_some() && p["turn"]["id"].as_str() != self.turn.as_deref() {
                    return Ok(());
                }
                self.cancel_tools();
                self.inputs.clear();
                if let Some(turn) = p["turn"]["id"].as_str() {
                    if self.finished.len() >= 64 {
                        self.finished.pop_front();
                    }
                    self.finished.push_back(turn.to_owned());
                }
                self.turn = None;
                self.streaming = false;
                self.summary = Default::default();
                self.approval = None;
                if self.collaboration_policy.is_none() {
                    let request_id = self.request_id + 1;
                    self.request_id += 2;
                    self.queue_rpcs.insert(request_id, QueueRpc::List);
                    rpc(
                        out,
                        request_id,
                        "thread/queue/list",
                        json!({"threadId": self.thread, "limit": 100}),
                    )?;
                }
                for (_, (id, message)) in self.steers.drain() {
                    emit(
                        tx,
                        Event::SteerFailed(
                            id,
                            message,
                            "当前回合已结束，补充消息尚未确认。".into(),
                        ),
                    )?;
                }
                let problem = p["turn"]["error"]["message"].as_str();
                let event = match p["turn"]["status"].as_str() {
                    Some("interrupted") => Event::Cancelled,
                    Some("failed") => Event::Error(problem.unwrap_or("Codex 执行失败。").into()),
                    _ => problem.map_or(Event::Done, |message| Event::Error(message.into())),
                };
                emit(tx, event)?
            }
            "error" if p["willRetry"] != true => emit(
                tx,
                Event::Error(
                    p["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex 请求失败")
                        .into(),
                ),
            )?,
            _ => {}
        }
        Ok(())
    }
    fn send(&mut self, r: Request, out: &mut Vec<u8>) -> Result<()> {
        ensure!(
            self.reader.is_none() && self.releasing.is_none(),
            "当前连接不可写"
        );
        match r {
            Request::Queue(message) => self.send(
                Request::QueueWithId {
                    id: Uuid::new_v4().to_string(),
                    message,
                },
                out,
            ),
            Request::QueueWithId {
                id: client_id,
                message,
            } => {
                self.request_id += 2;
                let request_id = self.request_id + 1;
                self.queue_rpcs.insert(
                    request_id,
                    QueueRpc::Add(client_id.clone(), message.clone()),
                );
                rpc(
                    out,
                    request_id,
                    "thread/queue/add",
                    json!({
                        "threadId": self.thread,
                        "clientUserMessageId": client_id,
                        "input": message.input()
                    }),
                )
            }
            Request::QueueRemove(id) => {
                self.request_id += 2;
                let request_id = self.request_id + 1;
                self.queue_rpcs.insert(request_id, QueueRpc::Update);
                rpc(
                    out,
                    request_id,
                    "thread/queue/delete",
                    json!({"threadId": self.thread, "queuedSubmissionId": id}),
                )
            }
            Request::QueueReorder(ids) => {
                self.request_id += 2;
                let request_id = self.request_id + 1;
                self.queue_rpcs.insert(request_id, QueueRpc::Update);
                rpc(
                    out,
                    request_id,
                    "thread/queue/reorder",
                    json!({"threadId": self.thread, "queuedSubmissionIds": ids}),
                )
            }
            Request::QueueStart(id) => {
                self.request_id += 2;
                let request_id = self.request_id + 1;
                self.queue_rpcs.insert(request_id, QueueRpc::Update);
                let mut params = json!({"threadId": self.thread});
                if let Some(id) = id {
                    params["queuedSubmissionId"] = json!(id);
                }
                rpc(out, request_id, "thread/queue/start", params)
            }
            Request::QueueList => {
                self.request_id += 2;
                self.queue_rpcs.insert(self.request_id + 1, QueueRpc::List);
                rpc(
                    out,
                    self.request_id + 1,
                    "thread/queue/list",
                    json!({"threadId": self.thread, "limit": 100}),
                )
            }
            Request::Release => {
                ensure!(
                    self.thread.is_some()
                        && self.turn.is_none()
                        && self.approval.is_none()
                        && self.inputs.is_empty()
                        && self.collaboration_policy.is_none(),
                    "当前会话无法交接"
                );
                self.releasing = Some(Instant::now());
                queue(
                    out,
                    json!({"id":"release","method":"thread/unsubscribe","params":{"threadId":self.thread}}),
                )
            }
            Request::Steer { id, message } => {
                let thread = self.thread.as_deref().context("会话尚未连接")?;
                let turn = self.turn.as_deref().context("当前回合尚未就绪")?;
                message.validate()?;
                self.tools = Default::default();
                self.request_id += 2;
                let request_id = self.request_id;
                self.steers.insert(request_id, (id, message.clone()));
                rpc(
                    out,
                    request_id,
                    "turn/steer",
                    json!({
                        "threadId": thread,
                        "expectedTurnId": turn,
                        "clientUserMessageId": self.steers[&request_id].0,
                        "input": message.input(),
                    }),
                )
            }
            Request::Review => {
                let thread = self.thread.as_deref().context("会话尚未连接")?;
                ensure!(self.turn.is_none(), "当前会话正在运行");
                self.tools = Default::default();
                self.request_id += 2;
                rpc(
                    out,
                    self.request_id,
                    "review/start",
                    json!({"threadId":thread,"target":{"type":"uncommittedChanges"},"delivery":"inline"}),
                )
            }
            Request::Send(text) => self.send(Request::Scheduled(text, None, None), out),
            Request::Skills(root) => queue(
                out,
                json!({"id":"skills","method":"skills/list","params":{"cwds":[root]}}),
            ),
            Request::ComposerRpc {
                token,
                method,
                params,
            } => {
                ensure!(
                    !token.is_empty() && token.len() <= 128 && method.len() <= 256,
                    "app-server 请求标识无效"
                );
                ensure!(
                    !self.composer_rpcs.contains_key(&token),
                    "app-server 请求仍在处理中"
                );
                self.composer_rpcs.insert(
                    token.clone(),
                    ComposerRpc {
                        method: method.clone(),
                        params: params.clone(),
                        pages: Vec::new(),
                        cursors: std::collections::HashSet::new(),
                    },
                );
                queue(out, json!({"id":token,"method":method,"params":params}))
            }
            Request::Answer(id, answers) => {
                let Some(index) = self.inputs.iter().position(|i| i == &id) else {
                    return Ok(());
                };
                self.inputs.remove(index);
                queue(out, json!({"id":id,"result":{"answers":answers}}))
            }
            Request::Scheduled(text, model, effort) => self.send(
                Request::Compose(Submission {
                    text,
                    model,
                    effort,
                    ..Default::default()
                }),
                out,
            ),
            Request::Compose(message) => {
                message.validate()?;
                self.tools = Default::default();
                self.request_id += 2;
                let mut params = json!({"threadId":self.thread});
                params["input"] = Value::Array(message.input());
                if let Some(model) = message.model {
                    params["model"] = json!(model)
                }
                if let Some(effort) = message.effort {
                    params["effort"] = json!(effort)
                }
                if self.collaboration_policy.is_none()
                    && let Some((approval, sandbox)) = sandbox_policy(&permission_mode())
                {
                    params["approvalPolicy"] = json!(approval);
                    params["sandboxPolicy"] = sandbox;
                }
                rpc(out, self.request_id, "turn/start", params)
            }
            Request::Stop => {
                self.cancel_tools();
                self.interrupt = self.turn.is_none();
                if self.turn.is_some() {
                    rpc(
                        out,
                        self.request_id + 1,
                        "turn/interrupt",
                        json!({"threadId":self.thread,"turnId":self.turn}),
                    )
                } else {
                    Ok(())
                }
            }
            Request::Decision(id, allow) => {
                ensure!(self.approval.as_ref() == Some(&id), "审批请求已失效");
                self.approval = None;
                queue(
                    out,
                    json!({"id":id,"result":{"decision":if allow{"accept"}else{"decline"}}}),
                )
            }
        }
    }
}
// A history action must not resume the thread, acquire its writer or start a turn.
struct Rename<'a> {
    thread: &'a str,
    name: &'a str,
    cancel: &'a AtomicBool,
    initialized: bool,
}
impl Rename<'_> {
    fn receive(&mut self, msg: &Value, out: &mut Vec<u8>) -> Result<bool> {
        if !msg["method"].is_null()
            || msg["id"].as_u64() != Some(if self.initialized { 2 } else { 1 })
        {
            return Ok(false);
        }
        if !msg["error"].is_null() {
            anyhow::bail!(
                "{}",
                msg["error"]["message"].as_str().unwrap_or("重命名失败")
            );
        }
        ensure!(msg["result"].is_object(), "Codex 返回了无效的响应");
        if self.initialized {
            return Ok(true);
        }
        self.initialized = true;
        queue(out, json!({"method":"initialized","params":{}}))?;
        rpc(
            out,
            2,
            "thread/name/set",
            json!({"threadId":self.thread,"name":self.name}),
        )?;
        Ok(false)
    }
}
pub(super) fn rename_thread(
    root: PathBuf,
    exe: PathBuf,
    thread: &str,
    name: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    ensure!(
        !thread.is_empty() && thread.len() <= 256 && !thread.chars().any(char::is_control),
        "会话 ID 无效"
    );
    ensure!(
        !name.trim().is_empty() && name.len() <= 1024 && !name.chars().any(char::is_control),
        "会话名称无效"
    );
    ensure!(!cancel.load(std::sync::atomic::Ordering::Acquire), "已取消");
    let (_requests, rx) = sync_channel(1);
    let (tx, _events) = async_channel::bounded(1);
    serve(
        root,
        exe,
        None,
        Agent::Codex,
        None,
        rx,
        &tx,
        Some(Rename {
            thread,
            name,
            cancel,
            initialized: false,
        }),
        Default::default(),
    )
}
fn serve(
    root: PathBuf,
    exe: PathBuf,
    resume: Option<String>,
    agent: Agent,
    collaboration_policy: Option<CollaborationPolicy>,
    rx: std::sync::mpsc::Receiver<Request>,
    tx: &async_channel::Sender<Event>,
    mut rename: Option<Rename<'_>>,
    mode: (bool, Arc<AtomicBool>),
) -> Result<()> {
    ensure!(
        root.is_dir() && root.canonicalize()? == root,
        "项目目录不存在或已变更。"
    );
    let mut claude = None;
    let mut pending = None;
    let mut cmd = if agent == Agent::Claude {
        let protocol = claude::Claude::new(resume.as_deref())?;
        if resume.is_some() {
            protocol.history(&root, tx)?;
        }
        let Ok(first) = rx.recv() else { return Ok(()) };
        let cmd = protocol.command(&root, &exe, &first, resume.is_some())?;
        pending = Some(first);
        claude = Some(protocol);
        cmd
    } else {
        workbench_core::codex::server_command(&root, &exe).map_err(|e| anyhow::anyhow!("{e}"))?
    };
    let mut child = cmd
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<()> {
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let mut errors = child.stderr.take().unwrap();
        for fd in [&input as &dyn std::os::fd::AsFd, &output, &errors] {
            fcntl_setfl(fd, fcntl_getfl(fd)? | OFlags::NONBLOCK)?;
        }
        let mut state = Protocol {
            start_read_only: mode.0,
            visible: mode.1,
            request_id: 2,
            collaboration_policy,
            ..Default::default()
        };
        let mut out = Vec::new();
        let mut written = 0;
        let mut line = Vec::new();
        let mut tail = Vec::new();
        let mut chunk = [0u8; 16384];
        let start = Instant::now();
        if claude.is_none() {
            rpc(
                &mut out,
                1,
                "initialize",
                json!({"clientInfo":{"name":"nullwave","title":"Nullwave","version":"1.2.0"},"capabilities":{"experimentalApi":true}}),
            )?;
        }
        let mut stopping = None;
        let mut reply_bytes = 0usize;
        let mut deferred = std::collections::VecDeque::new();
        loop {
            if let Some(op) = &rename {
                ensure!(
                    !op.cancel.load(std::sync::atomic::Ordering::Acquire),
                    "已取消"
                );
                ensure!(start.elapsed() < Duration::from_secs(15), "重命名超时");
            }
            if tx.is_closed() {
                return Ok(());
            }
            if state.released {
                return Ok(());
            }
            if let Some(start) = state.releasing {
                ensure!(
                    start.elapsed() < Duration::from_secs(10),
                    "等待 Codex 释放会话超时"
                );
            }
            if let Some(reader) = &mut state.reader {
                reader.poll(&mut out)?;
            }
            let connected = state.reader.is_some()
                || state.thread.is_some()
                || claude.as_ref().is_some_and(|protocol| protocol.ready);
            if !connected {
                ensure!(
                    start.elapsed() < Duration::from_secs(90),
                    "Agent 连接超时。"
                )
            }
            if stopping.is_some_and(|since: Instant| since.elapsed() >= Duration::from_secs(3)) {
                emit(tx, Event::Cancelled)?;
                return Ok(());
            }
            if state.interrupt && state.turn.is_some() {
                state.send(Request::Stop, &mut out)?;
            }
            let next = if out.len() >= WRITE_BACKLOG {
                None
            } else if connected {
                if let Some(request) = pending.take().or_else(|| deferred.pop_front()) {
                    Some(request)
                } else {
                    match rx.try_recv() {
                        Ok(r) => Some(r),
                        Err(TryRecvError::Disconnected) => return Ok(()),
                        Err(TryRecvError::Empty) => None,
                    }
                }
            } else if pending.is_some() {
                // Stop must work during initialization, including a stalled handshake.
                match rx.try_recv() {
                    Ok(Request::Stop) => {
                        emit(tx, Event::Cancelled)?;
                        return Ok(());
                    }
                    Ok(r) => {
                        ensure!(deferred.len() < 8, "等待连接时请求过多");
                        deferred.push_back(r);
                        None
                    }
                    Err(TryRecvError::Disconnected) => return Ok(()),
                    Err(TryRecvError::Empty) => None,
                }
            } else {
                match rx.try_recv() {
                    Ok(r) => Some(r),
                    Err(TryRecvError::Disconnected) => return Ok(()),
                    Err(TryRecvError::Empty) => None,
                }
            };
            // Requests queued before an occupied writer was detected are never
            // forwarded to a reader. ReadOnly restores the unsent draft.
            if let Some(r) = next.filter(|_| state.reader.is_none()) {
                if matches!(r, Request::Stop) {
                    if !connected {
                        emit(tx, Event::Cancelled)?;
                        return Ok(());
                    }
                    stopping = Some(Instant::now());
                }
                if !connected {
                    pending = Some(r)
                } else {
                    if let Request::Send(t) | Request::Scheduled(t, ..) = &r {
                        emit(tx, Event::Started(t.clone()))?;
                    } else if let Request::Compose(message) = &r {
                        emit(tx, Event::Started(message.preview()))?;
                    } else if matches!(r, Request::Steer { .. }) {
                        let request_id = state.request_id + 2;
                        if let Err(error) = state.send(r, &mut out) {
                            let pending = state.steers.remove(&request_id);
                            if let Some((client_id, message)) = pending {
                                emit(
                                    tx,
                                    Event::SteerFailed(client_id, message, error.to_string()),
                                )?;
                            }
                        }
                        continue;
                    }
                    if let Some(c) = &mut claude {
                        c.send(r, &mut out)?
                    } else {
                        state.send(r, &mut out)?
                    }
                }
            }
            state.poll_approval(&mut out, tx)?;
            let mut progressed = false;
            if !out.is_empty() {
                match input.write(&out[written..]) {
                    Ok(0) => anyhow::bail!("Codex 输入已关闭"),
                    Ok(n) => {
                        progressed = true;
                        written += n;
                        // Do not move the remaining megabytes after every short pipe write.
                        if written == out.len() {
                            out.clear();
                            written = 0;
                        } else if written >= 1024 * 1024 && written >= out.len() / 2 {
                            out.drain(..written);
                            written = 0;
                        }
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if let Ok(n) = errors.read(&mut chunk) {
                tail.extend_from_slice(&chunk[..n]);
                tail.drain(..tail.len().saturating_sub(4096));
            }
            match output.read(&mut chunk) {
                Ok(0) => anyhow::bail!("Codex 已退出 {}", String::from_utf8_lossy(&tail)),
                Ok(n) => {
                    if rename.is_some() {
                        reply_bytes += n;
                        ensure!(reply_bytes <= 1024 * 1024, "重命名响应过大");
                    }
                    for &b in &chunk[..n] {
                        if b == b'\n' {
                            if !line.is_empty() {
                                let msg: Value = serde_json::from_slice(&line)?;
                                if let Some(op) = &mut rename {
                                    if op.receive(&msg, &mut out)? {
                                        return Ok(());
                                    }
                                } else if let Some(c) = &mut claude {
                                    if c.receive(msg, &mut out, tx)? {
                                        drop(input);
                                        return Ok(());
                                    }
                                } else {
                                    if msg["method"] == "turn/completed"
                                        && msg["params"]["threadId"].as_str()
                                            == state.thread.as_deref()
                                        && msg["params"]["turn"]["id"].as_str()
                                            == state.turn.as_deref()
                                    {
                                        stopping = None;
                                        state.interrupt = false;
                                    }
                                    state.receive(msg, &root, resume.as_deref(), &mut out, tx)?;
                                }
                                line.clear();
                            }
                        } else {
                            // A resumed turn can include large base64 image payloads.
                            line.push(b);
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if child.try_wait()?.is_some() {
                        anyhow::bail!("Codex 已退出 {}", String::from_utf8_lossy(&tail))
                    }
                    if !progressed {
                        std::thread::sleep(Duration::from_millis(if out.is_empty() {
                            20
                        } else {
                            1
                        }));
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
    })();
    if !matches!(child.try_wait(), Ok(Some(_))) {
        // SAFETY: process_group(0) created an isolated group for this still-owned child.
        unsafe {
            libc::kill(-(child.id() as i32), libc::SIGKILL);
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    #[test]
    fn protocol_skips_file_change_replayed_after_resume() {
        let item = json!({
            "type":"fileChange",
            "id":"same-edit",
            "status":"completed",
            "changes":[{"path":"src/main.rs","kind":"update","diff":"+fn ready() {}\n"}]
        });
        let mut protocol = Protocol::default();
        let (sink, events) = async_channel::unbounded();
        let root = Path::new("/project");
        let mut out = Vec::new();
        protocol
            .receive(
                json!({
                    "id":2,
                    "result":{"thread":{"id":"thread-1","turns":[
                        {"id":"turn-a","items":[item.clone()]}
                    ]}}
                }),
                root,
                Some("thread-1"),
                &mut out,
                &sink,
            )
            .unwrap();
        protocol
            .receive(
                json!({
                    "method":"item/completed",
                    "params":{"threadId":"thread-1","turnId":"turn-a","item":item}
                }),
                root,
                Some("thread-1"),
                &mut out,
                &sink,
            )
            .unwrap();

        let work_events = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| matches!(event, Event::Work(_)))
            .count();
        assert_eq!(work_events, 1);
    }

    #[test]
    fn one_escaped_message_can_exceed_the_transport_backlog_budget() {
        let mut out = Vec::new();
        queue(&mut out, Value::String("\n".repeat(36 * 1024 * 1024 + 1))).unwrap();
        assert!(out.ends_with(b"\\n\"\n"));
    }

    #[test]
    fn direct_send_accepts_long_workbench_text() {
        let (tx, rx) = sync_channel(1);
        let mut chat = Chat {
            tx: Some(tx),
            ..Default::default()
        };
        chat.request(Request::Send("甲".repeat(30000))).unwrap();
        assert!(matches!(rx.try_recv(), Ok(Request::Send(t)) if t.len() == 90000));
    }
    #[test]
    fn long_replies_scroll_in_the_transcript_and_reset_on_replacement() {
        let mut c = Chat::default();
        c.push("你".into(), "开始".into());
        c.push("Codex".into(), "段落内容\n".repeat(10000));
        c.push("你".into(), "末尾".into());
        let log = c.transcript_list();
        assert!(
            log.item_count() > 3,
            "long reply needs multiple transcript items"
        );
        c.follow_output(false);
        log.scroll_to(gpui::ListOffset {
            item_ix: 2,
            offset_in_item: gpui::px(3.),
        });
        c.handle(Event::Append("新内容".into()));
        assert_eq!(c.transcript_list().logical_scroll_top().item_ix, 2);
        c.read_only = true;
        c.handle(Event::Snapshot(vec![Event::Text(
            "Codex".into(),
            "短消息".into(),
        )]));
        assert_eq!(c.transcript_list().item_count(), 1);
        assert!(!log.is_following_tail());
    }

    #[test]
    fn markdown_invalidates_streams_snapshots_and_truncation() {
        let mut c = Chat::default();
        let first = c.markdown(0, "**一**").unwrap();
        assert!(Arc::ptr_eq(&first, &c.markdown(0, "**一**").unwrap()));
        assert!(!Arc::ptr_eq(&first, &c.markdown(0, "**一二**").unwrap()));
        assert_eq!(c.markdown_cache.borrow().len(), 1);
        for _ in 0..301 {
            c.push("你".into(), "消息".into());
        }
        c.trim_history(2 * ROW_COST);
        assert!(c.markdown_cache.borrow().is_empty());
        c.markdown(1, "消息");
        c.read_only = true;
        c.handle(Event::Snapshot(vec![Event::Text(
            "你".into(),
            "另一条".into(),
        )]));
        assert!(c.markdown_cache.borrow().is_empty());
    }
    #[test]
    fn markdown_budget_evicts_least_recently_used() {
        let c = Chat::default();
        c.markdown(0, "A");
        c.markdown(1, "B");
        c.markdown(0, "A");
        for e in c.markdown_cache.borrow_mut().iter_mut() {
            e.bytes = MARKDOWN_CACHE_BYTES / 2;
        }
        c.markdown(2, "C");
        let stored = c.markdown_cache.borrow();
        assert_eq!(stored.iter().map(|e| e.index).collect::<Vec<_>>(), [0, 2]);
        assert!(stored.iter().map(|e| e.bytes).sum::<usize>() <= MARKDOWN_CACHE_BYTES);
    }

    #[test]
    fn messages_larger_than_sixty_four_mib_are_retained_and_can_stream_more() -> Result<()> {
        let content = "x".repeat(64 * 1024 * 1024 + 4096);
        let (sink, events) = async_channel::bounded(2);
        transcript(&json!({"type":"agentMessage","text":content}), &sink)?;
        let mut chat = Chat::default();
        chat.handle(events.try_recv()?);
        chat.stream_open = true;
        chat.handle(Event::Append("\n消息结尾 末尾标记".into()));

        let value = &chat.messages[0].1;
        assert!(value.len() > 64 * 1024 * 1024);
        assert!(value.starts_with('x'));
        assert!(value.ends_with("\n消息结尾 末尾标记"));
        assert!(chat.transcript_list().item_count() > 1000);
        Ok(())
    }

    #[test]
    fn regression_resume_reaches_first_turn_and_keeps_top_on_append() -> Result<()> {
        let mut protocol = Protocol::default();
        let (sink, events) = async_channel::unbounded();
        let turns:Vec<_> = (0..82).map(|n| json!({"id":n.to_string(),"items":
            (0..5).map(|i| json!({"type":"agentMessage","text":format!("row {}",n*5+i)})).collect::<Vec<_>>() })).collect();
        protocol.receive(
            json!({"id":2,"result":{"thread":{"id":"mine","turns":turns}}}),
            std::path::Path::new("/project"),
            Some("mine"),
            &mut vec![],
            &sink,
        )?;
        let mut chat = Chat::default();
        while let Ok(event) = events.try_recv() {
            chat.handle(event)
        }
        assert_eq!(chat.messages.first().map(|r| r.1.as_str()), Some("row 0"));
        assert_eq!(chat.messages.len(), 410);
        let list = chat.transcript_list();
        list.scroll_to(gpui::ListOffset {
            item_ix: 0,
            offset_in_item: gpui::px(0.),
        });
        chat.handle(Event::Append("new".into()));
        assert_eq!(chat.transcript_list().logical_scroll_top().item_ix, 0);
        assert!(!list.is_following_tail());
        Ok(())
    }
    #[test]
    fn jump_to_top_disables_tail_follow_for_long_messages() {
        let mut chat = Chat::default();
        chat.push("你".into(), "最早消息".into());
        chat.push("Codex".into(), "长消息内容\n".repeat(20_000));
        chat.push("你".into(), "最后消息".into());
        let list = chat.transcript_list();
        assert!(list.is_following_tail());

        chat.jump_to_start();
        assert_eq!(list.logical_scroll_top().item_ix, 0);
        assert!(!list.is_following_tail());

        chat.handle(Event::Append("继续输出".into()));
        assert_eq!(chat.transcript_list().logical_scroll_top().item_ix, 0);
        assert!(!list.is_following_tail());
    }
    #[test]
    fn regression_tool_output_produces_image_operation() {
        let event = json!({"type":"functionCallOutput","name":"view_image","id":"1","output":[{"type":"localImage","path":"photo.png"}]});
        let op = Operation::parse(&event, "t", false).expect("image operation");
        assert_eq!(op.symbol(), "photo");
        assert_eq!(op.images[0].as_ref(), "photo.png");
    }
    #[test]
    fn transcript_tail_preserves_pause_and_caps_history() {
        let mut c = Chat::default();
        c.push("你".into(), "hello".into());
        let list = c.transcript_list();
        assert!(list.is_following_tail());
        c.follow_output(false);
        for _ in 0..305 {
            c.push("你".into(), "hi".into());
            c.transcript_list();
        }
        assert_eq!(list.item_count(), 306);
        assert_eq!(c.messages[0].1, "hello");
        c.trim_history(64 * ROW_COST);
        assert!(list.item_count() < 64 && c.history_trimmed);
        assert_eq!(list.item_count(), c.messages.len());
        assert!(!list.is_following_tail());
        c.follow_output(true);
        assert!(list.is_following_tail());
    }
    #[test]
    fn rename_requires_matching_ack_and_never_resumes() -> Result<()> {
        let cancel = AtomicBool::new(false);
        let mut op = Rename {
            thread: "original",
            name: "新标题",
            cancel: &cancel,
            initialized: false,
        };
        let mut out = Vec::new();
        assert!(!op.receive(&json!({"id":2,"result":{}}), &mut out)?);
        assert!(out.is_empty());
        assert!(!op.receive(&json!({"id":1,"result":{}}), &mut out)?);
        let messages: Vec<Value> = serde_json::Deserializer::from_slice(&out)
            .into_iter()
            .collect::<std::result::Result<_, _>>()?;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["method"], "initialized");
        assert_eq!(
            messages[1],
            json!({"id":2,"method":"thread/name/set","params":{"threadId":"original","name":"新标题"}})
        );
        assert!(!op.receive(&json!({"id":3,"result":{}}), &mut out)?);
        assert!(
            op.receive(&json!({"id":2,"error":{"message":"失败"}}), &mut out)
                .is_err()
        );
        assert!(op.receive(&json!({"id":2,"result":{}}), &mut out)?);
        Ok(())
    }
    #[test]
    fn review_is_bound_to_the_current_thread_and_renders_results() -> Result<()> {
        let mut p = Protocol::default();
        let mut out = vec![];
        assert!(p.send(Request::Review, &mut out).is_err());
        p.thread = Some("mine".into());
        p.request_id = 2;
        p.send(Request::Review, &mut out)?;
        assert_eq!(
            serde_json::from_slice::<Value>(&out)?,
            json!({"id":4,"method":"review/start","params":{"threadId":"mine","delivery":"inline","target":{"type":"uncommittedChanges"}}})
        );
        let (tx, rx) = async_channel::bounded(2);
        for id in ["other", "mine"] {
            p.receive(json!({"method":"item/completed","params":{"threadId":id,"item":{"type":"exitedReviewMode","review":id}}}), std::path::Path::new("/"),None,&mut out,&tx)?;
        }
        assert!(
            matches!(rx.try_recv(), Ok(Event::Text(role, text)) if role=="Codex" && text=="mine")
        );
        assert!(rx.is_empty());
        Ok(())
    }
    #[test]
    fn composer_rpc_preserves_app_server_pages_and_requests_next_cursor() -> Result<()> {
        let mut protocol = Protocol::default();
        let mut out = Vec::new();
        let (tx, rx) = async_channel::unbounded();
        protocol.send(
            Request::ComposerRpc {
                token: "menu-request".into(),
                method: "model/list".into(),
                params: json!({"limit":100}),
            },
            &mut out,
        )?;
        assert_eq!(
            serde_json::from_str::<Value>(std::str::from_utf8(&out)?.trim())?,
            json!({"id":"menu-request","method":"model/list","params":{"limit":100}})
        );
        out.clear();
        protocol.receive(
            json!({"id":"menu-request","result":{"data":[{"id":"z-first"},{"id":"a-second"}],"nextCursor":"page-2"}}),
            std::path::Path::new("/project"),
            None,
            &mut out,
            &tx,
        )?;
        assert_eq!(
            serde_json::from_str::<Value>(std::str::from_utf8(&out)?.trim())?,
            json!({"id":"menu-request","method":"model/list","params":{"limit":100,"cursor":"page-2"}})
        );
        out.clear();
        protocol.receive(
            json!({"id":"menu-request","result":{"data":[{"id":"m-third"}]}}),
            std::path::Path::new("/project"),
            None,
            &mut out,
            &tx,
        )?;
        let Event::ComposerRpc(token, Ok(pages)) = rx.try_recv()? else {
            anyhow::bail!("分页 app-server 选项应作为完整响应返回")
        };
        assert_eq!(token, "menu-request");
        assert_eq!(
            pages
                .iter()
                .flat_map(|page| page["data"].as_array().into_iter().flatten())
                .filter_map(|row| row["id"].as_str())
                .collect::<Vec<_>>(),
            ["z-first", "a-second", "m-third"]
        );
        Ok(())
    }
    #[test]
    fn steer_ack_is_scoped_and_failure_restores_the_submission() -> Result<()> {
        let mut protocol = Protocol {
            thread: Some("thread-7".into()),
            turn: Some("turn-9".into()),
            request_id: 2,
            ..Default::default()
        };
        let message = Submission {
            text: "保留这个要求".into(),
            ..Default::default()
        };
        let mut out = Vec::new();
        protocol.send(
            Request::Steer {
                id: "client-1".into(),
                message: message.clone(),
            },
            &mut out,
        )?;
        let request: Value = serde_json::from_slice(&out)?;
        assert_eq!(
            request,
            json!({
                "id": 4,
                "method": "turn/steer",
                "params": {
                    "threadId": "thread-7",
                    "expectedTurnId": "turn-9",
                    "clientUserMessageId": "client-1",
                    "input": [{"type":"text","text":"保留这个要求","text_elements":[]}]
                }
            })
        );
        let (tx, rx) = async_channel::bounded(8);
        protocol.receive(
            json!({"id":4,"result":{}}),
            std::path::Path::new("/"),
            None,
            &mut out,
            &tx,
        )?;
        assert!(matches!(rx.try_recv()?, Event::SteerAccepted(id) if id=="client-1"));

        protocol.send(
            Request::Steer {
                id: "client-2".into(),
                message: message.clone(),
            },
            &mut out,
        )?;
        protocol.receive(
            json!({"id":6,"error":{"message":"active turn is not steerable"}}),
            std::path::Path::new("/"),
            None,
            &mut out,
            &tx,
        )?;
        let Event::SteerFailed(id, failed, problem) = rx.try_recv()? else {
            panic!("expected a scoped steer failure")
        };
        assert_eq!(id, "client-2");
        assert_eq!(failed.text, message.text);
        assert_eq!(problem, "active turn is not steerable");

        let mut chat = Chat {
            draft: "newer draft".into(),
            ..Default::default()
        };
        chat.handle(Event::SteerFailed(
            "client-2".into(),
            failed,
            "request failed".into(),
        ));
        assert_eq!(chat.draft, "newer draft");
        assert_eq!(chat.queued.front().unwrap().text, "保留这个要求");
        assert_eq!(chat.messages.last().unwrap().0, "错误");
        Ok(())
    }
    #[test]
    fn steer_is_not_shown_as_history_before_the_server_echo() {
        let (tx, _rx) = std::sync::mpsc::sync_channel(4);
        let mut chat = Chat {
            busy: true,
            turn: Some("turn-9".into()),
            tx: Some(tx),
            ..Default::default()
        };
        chat.request(Request::Steer {
            id: "client-1".into(),
            message: Submission {
                text: "补充条件".into(),
                ..Default::default()
            },
        })
        .unwrap();
        assert!(chat.messages.is_empty());
        assert_eq!(chat.pending_steers.len(), 1);
        chat.handle(Event::SteerAccepted("client-1".into()));
        assert!(chat.pending_steers[0].accepted);
        chat.handle(Event::Text("你".into(), "补充条件".into()));
        assert!(chat.pending_steers.is_empty());
        assert_eq!(chat.messages[0], ("你".into(), "补充条件".into()));
    }

    #[test]
    fn regular_send_deduplicates_the_server_echo() {
        let mut chat = Chat::default();
        chat.agent = Agent::Codex;
        chat.handle(Event::Started("检查这个文件".into()));
        assert_eq!(chat.messages, vec![("你".into(), "检查这个文件".into())]);
        chat.handle(Event::Text("你".into(), "检查这个文件".into()));
        assert_eq!(chat.messages, vec![("你".into(), "检查这个文件".into())]);
        chat.handle(Event::Text("Codex".into(), "已完成".into()));
        chat.handle(Event::Started("再次检查".into()));
        chat.handle(Event::Text("你".into(), "再次检查".into()));
        assert_eq!(chat.messages.len(), 3);
    }
    #[test]
    fn turn_start_response_sets_the_active_turn_even_without_a_notification() -> Result<()> {
        let mut protocol = Protocol {
            thread: Some("thread-7".into()),
            request_id: 4,
            ..Default::default()
        };
        let (tx, rx) = async_channel::bounded(4);
        protocol.receive(
            json!({"id":4,"result":{"turn":{"id":"turn-9"}}}),
            std::path::Path::new("/"),
            None,
            &mut Vec::new(),
            &tx,
        )?;
        assert_eq!(protocol.turn.as_deref(), Some("turn-9"));
        assert!(matches!(rx.try_recv()?, Event::Turn(id) if id=="turn-9"));
        Ok(())
    }
    #[test]
    fn non_steerable_supplement_retries_after_the_turn_finishes() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let mut chat = Chat {
            busy: true,
            turn: Some("turn-9".into()),
            tx: Some(tx),
            pending_steers: std::collections::VecDeque::from([PendingSteer {
                id: "client-1".into(),
                preview: "保留这个要求".into(),
                image_count: 0,
                accepted: false,
                message: Submission {
                    text: "保留这个要求".into(),
                    ..Default::default()
                },
            }]),
            ..Default::default()
        };
        chat.handle(Event::SteerFailed(
            "client-1".into(),
            Submission {
                text: "保留这个要求".into(),
                ..Default::default()
            },
            "active turn is not steerable".into(),
        ));
        assert!(
            chat.queued
                .front()
                .is_some_and(|item| item.text == "保留这个要求")
        );
        chat.handle(Event::Cancelled);
        assert!(matches!(
            rx.try_recv(),
            Ok(Request::Compose(message)) if message.text == "保留这个要求"
        ));
        assert!(chat.busy);
        assert!(!chat.retry_steer);
    }
    #[test]
    fn app_server_queue_is_scoped_confirmed_and_mutable() -> Result<()> {
        let mut protocol = Protocol {
            thread: Some("thread-7".into()),
            request_id: 2,
            ..Default::default()
        };
        let mut out = Vec::new();
        let message = Submission {
            text: "稍后执行".into(),
            ..Default::default()
        };
        protocol.send(
            Request::QueueWithId {
                id: "client-queue-1".into(),
                message,
            },
            &mut out,
        )?;
        let add: Value = serde_json::from_slice(&out)?;
        assert_eq!(add["method"], "thread/queue/add");
        assert_eq!(add["id"], 5);
        assert_eq!(add["params"]["threadId"], "thread-7");
        assert_eq!(add["params"]["clientUserMessageId"], "client-queue-1");
        assert_eq!(
            add["params"]["input"][0],
            json!({"type":"text","text":"稍后执行","text_elements":[]})
        );
        let (tx, rx) = async_channel::bounded(8);
        protocol.receive(
            json!({"id":5,"result":{"queuedSubmission":{
                "id":"queued-1",
                "clientUserMessageId":"client-queue-1",
                "input":[{"type":"text","text":"稍后执行"}]
            }}}),
            std::path::Path::new("/"),
            None,
            &mut out,
            &tx,
        )?;
        assert!(matches!(
            rx.try_recv()?,
            Event::QueueAdded(id, item)
                if id=="client-queue-1" && item.id=="queued-1" && item.preview=="稍后执行"
        ));
        protocol.send(Request::QueueReorder(vec!["queued-1".into()]), &mut out)?;
        let reorder: Value = std::str::from_utf8(&out)?
            .lines()
            .last()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap();
        assert_eq!(reorder["method"], "thread/queue/reorder");
        assert_eq!(reorder["params"]["threadId"], "thread-7");
        assert_eq!(
            reorder["params"]["queuedSubmissionIds"],
            json!(["queued-1"])
        );
        protocol.send(Request::QueueStart(Some("queued-1".into())), &mut out)?;
        let lines = std::str::from_utf8(&out)?.lines().collect::<Vec<_>>();
        let start: Value = serde_json::from_str(lines.last().unwrap())?;
        assert_eq!(start["method"], "thread/queue/start");
        assert_eq!(start["params"]["queuedSubmissionId"], "queued-1");
        Ok(())
    }
    #[test]
    fn queued_composer_is_restored_on_server_failure_and_never_sent_locally() {
        let (tx, rx) = std::sync::mpsc::sync_channel(4);
        let mut chat = Chat {
            agent: Agent::Codex,
            busy: true,
            turn: Some("turn-9".into()),
            draft: "稍后执行".into(),
            tx: Some(tx),
            ..Default::default()
        };
        chat.enqueue().unwrap();
        assert!(chat.draft.is_empty());
        assert!(chat.queued.is_empty());
        let Ok(Request::QueueWithId { id, message }) = rx.try_recv() else {
            panic!("queue submission must use the app-server API")
        };
        assert_eq!(message.text, "稍后执行");
        chat.pending_queue.insert(id.clone(), message.clone());
        chat.handle(Event::QueueFailed(id, message, "queue rejected".into()));
        assert_eq!(chat.draft, "稍后执行");
        assert!(chat.pending_queue.is_empty());
    }
    #[test]
    fn resume_sends_the_selected_directory_and_checks_the_reply() -> Result<()> {
        let mut state = Protocol::default();
        let mut out = Vec::new();
        let (tx, rx) = async_channel::bounded(4);
        let path = std::path::Path::new("/original");
        state.receive(
            json!({"id":1,"result":{}}),
            path,
            Some("abc"),
            &mut out,
            &tx,
        )?;
        let rpc: Value = serde_json::from_str(std::str::from_utf8(&out)?.lines().last().unwrap())?;
        assert_eq!(rpc["method"], "thread/resume");
        assert_eq!(rpc["params"]["cwd"], "/original");
        for (id, cwd) in [
            ("abc", "/destination"),
            ("other", "/original"),
            ("abc", "/original"),
        ] {
            let response = json!({"id":2,"result":{"thread":{"id":id,"cwd":cwd}}});
            let result = state.receive(response, path, Some("abc"), &mut out, &tx);
            if id == "abc" && cwd == "/original" {
                result?;
                assert!(matches!(rx.try_recv()?, Event::Ready(id) if id == "abc"));
            } else {
                assert!(result.is_err() && rx.is_empty());
            }
        }
        Ok(())
    }
    #[test]
    fn missing_rollout_enters_read_only_recovery_state() -> Result<()> {
        let mut state = Protocol::default();
        let mut out = Vec::new();
        let (tx, rx) = async_channel::bounded(4);
        let path = std::path::Path::new("/original");
        state.receive(
            json!({"id":1,"result":{}}),
            path,
            Some("abc"),
            &mut out,
            &tx,
        )?;
        state.receive(
            json!({"id":2,"error":{"message":"No Rollout Found for thread id abc"}}),
            path,
            Some("abc"),
            &mut out,
            &tx,
        )?;
        let event = rx.try_recv()?;
        assert!(matches!(
            event,
            Event::ReadOnly(Some(message))
                if message.contains("本机没有") && message.contains("Codex 记录")
        ));
        assert!(state.released);
        assert!(!String::from_utf8_lossy(&out).contains("thread/start"));
        Ok(())
    }
    #[test]
    fn protocol_scopes_stream_and_approval() -> Result<()> {
        let mut state = Protocol::default();
        let mut out = Vec::new();
        let (tx, rx) = async_channel::bounded(12);
        let path = std::path::Path::new("/tmp");
        for msg in [
            json!({"id":1,"result":{}}),
            json!({"id":2,"result":{"thread":{"id":"x"}}}),
            json!({"method":"item/agentMessage/delta","params":{"threadId":"y","delta":"wrong"}}),
            json!({"method":"item/agentMessage/delta","params":{"threadId":"x","delta":"正确"}}),
            json!({"id":8,"method":"item/commandExecution/requestApproval","params":{"threadId":"x","command":"echo test"}}),
        ] {
            state.receive(msg, path, None, &mut out, &tx)?;
        }
        assert!(matches!(rx.try_recv()?, Event::Ready(_)));
        assert!(matches!(rx.try_recv()?,Event::Append(t) if t=="正确"));
        assert!(matches!(rx.try_recv()?, Event::Approval(..)));
        assert!(
            state
                .send(Request::Decision(json!(77), true), &mut out)
                .is_err()
        );
        state.send(Request::Decision(json!(8), false), &mut out)?;
        assert!(String::from_utf8(out)?.contains("decline"));
        Ok(())
    }
    #[test]
    fn permission_modes_match_agent_policy() {
        assert!(sandbox_policy("toolDefault").is_none());
        let (approval, workspace) = sandbox_policy("workspace").unwrap();
        assert_eq!(approval, "on-request");
        assert_eq!(workspace["type"], "workspaceWrite");
        let (approval, unrestricted) = sandbox_policy("unrestricted").unwrap();
        assert_eq!(approval, "never");
        assert_eq!(unrestricted["type"], "dangerFullAccess");
    }
}

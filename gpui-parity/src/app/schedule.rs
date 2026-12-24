//! Foundation dates in scheduled-tasks.json are seconds since 2001-01-01 UTC.
//! A single worker owns the schedule, persists occurrences before dispatch and
//! never reads or changes the foreground project's selection.
use super::store::Metadata;
use anyhow::{Context as _, Result, ensure};
use jiff::{
    Timestamp, Zoned,
    civil::Date,
    tz::{AmbiguousOffset, TimeZone},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeSet, HashSet},
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use uuid::Uuid;

const EPOCH: i64 = 978_307_200;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const FILE: &str = "scheduled-tasks.json";
pub const DAYS: [(i8, &str); 7] = [
    (2, "一"),
    (3, "二"),
    (4, "三"),
    (5, "四"),
    (6, "五"),
    (7, "六"),
    (1, "日"),
];
pub fn now() -> f64 {
    Timestamp::now().as_microsecond() as f64 / 1e6 - EPOCH as f64
}
pub fn local_time(at: f64, zone: &TimeZone) -> Option<Zoned> {
    Timestamp::from_second((at.floor() as i64).checked_add(EPOCH)?)
        .ok()
        .map(|t| t.to_zoned(zone.clone()))
}
pub fn date_text(at: f64, zone: &TimeZone) -> String {
    let Some(t) = local_time(at, zone) else {
        return "—".into();
    };
    let weekday = DAYS[t.weekday().to_monday_zero_offset() as usize].1;
    format!(
        "{}月{}日 周{} {:02}:{:02}",
        t.month(),
        t.day(),
        weekday,
        t.hour(),
        t.minute()
    )
}
fn version() -> u8 {
    1
}
fn enabled() -> bool {
    true
}
fn monday() -> BTreeSet<i8> {
    BTreeSet::from([2])
}
fn new_id() -> Uuid {
    Uuid::new_v4()
}
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Frequency {
    #[default]
    Daily,
    Weekdays,
    Weekly,
    Once,
}
impl Frequency {
    pub fn title(self) -> &'static str {
        match self {
            Self::Daily => "每天",
            Self::Weekdays => "工作日",
            Self::Weekly => "每周",
            Self::Once => "仅一次",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Agent {
    #[default]
    Codex,
    Claude,
}
impl Agent {
    pub fn title(self) -> &'static str {
        if self == Self::Codex {
            "Codex"
        } else {
            "Claude Code"
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Notification {
    #[default]
    Important,
    Always,
    Never,
}
impl Notification {
    pub fn title(self) -> &'static str {
        match self {
            Self::Important => "仅重要更新",
            Self::Always => "每次完成后",
            Self::Never => "不通知",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Missed {
    #[default]
    Skip,
    CatchUp,
}
impl Missed {
    pub fn title(self) -> &'static str {
        if self == Self::Skip {
            "跳过，等待下次执行"
        } else {
            "恢复后补执行一次"
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub frequency: Frequency,
    pub hour: i8,
    pub minute: i8,
    pub time_zone_identifier: String,
    #[serde(default = "monday")]
    pub weekdays: BTreeSet<i8>,
    pub once_date: Option<f64>,
    #[serde(flatten)]
    extra: Metadata,
}
impl Default for Schedule {
    fn default() -> Self {
        Self {
            frequency: Frequency::Daily,
            hour: 9,
            minute: 0,
            time_zone_identifier: TimeZone::system().iana_name().unwrap_or("UTC").into(),
            weekdays: monday(),
            once_date: None,
            extra: Metadata::new(),
        }
    }
}
impl Schedule {
    pub fn zone(&self) -> Result<TimeZone> {
        TimeZone::get(&self.time_zone_identifier).context("请选择有效的时区。")
    }
    fn validate(&self) -> Result<()> {
        self.zone()?;
        ensure!(
            (0..24).contains(&self.hour) && (0..60).contains(&self.minute),
            "请输入有效的执行时间。"
        );
        ensure!(
            (self.frequency != Frequency::Weekly || !self.weekdays.is_empty())
                && self.weekdays.iter().all(|n| (1..=7).contains(n)),
            "请至少选择一个有效的星期。"
        );
        ensure!(
            self.frequency != Frequency::Once
                || self
                    .once_date
                    .and_then(|at| local_time(at, &TimeZone::UTC))
                    .is_some(),
            "请选择执行日期。"
        );
        Ok(())
    }
    pub fn instant(&self, day: Date, zone: &TimeZone) -> Option<f64> {
        if !(0..24).contains(&self.hour) || !(0..60).contains(&self.minute) {
            return None;
        }
        let local = zone.to_ambiguous_timestamp(day.at(self.hour, self.minute, 0, 0));
        // Foundation .nextTime advances a missing wall time to the gap's end.
        // For a repeated time it uses the first of the two instants.
        let t = match local.offset() {
            AmbiguousOffset::Gap { .. } => {
                zone.following(local.earlier().ok()?).next()?.timestamp()
            }
            _ => local.earlier().ok()?,
        };
        (t.to_zoned(zone.clone()).date() == day).then_some((t.as_second() - EPOCH) as f64)
    }
    fn occurrence(&self, at: f64, future: bool) -> Option<f64> {
        let matches = |t: f64| (t > at) == future;
        if self.frequency == Frequency::Once {
            return self.once_date.filter(|t| matches(*t));
        }
        let zone = self.zone().ok()?;
        let mut date = local_time(at, &zone)?.date();
        for _ in 0..=8 {
            let weekday = date.weekday().to_sunday_one_offset();
            let allowed = match self.frequency {
                Frequency::Weekly => self.weekdays.contains(&weekday),
                Frequency::Weekdays => (2..=6).contains(&weekday),
                _ => true,
            };
            if allowed && let Some(t) = self.instant(date, &zone).filter(|t| matches(*t)) {
                return Some(t);
            }
            date = if future {
                date.tomorrow()
            } else {
                date.yesterday()
            }
            .ok()?;
        }
        None
    }
    pub fn next(&self, at: f64) -> Option<f64> {
        self.occurrence(at, true)
    }
    pub fn description(&self, cron: bool) -> String {
        if self.frequency == Frequency::Once {
            return self
                .once_date
                .and_then(|t| self.zone().ok().map(|z| date_text(t, &z)))
                .map(|s| format!("一次性 · {s}"))
                .unwrap_or_else(|| "仅一次".into());
        }
        if cron {
            let days = match self.frequency {
                Frequency::Weekly => self
                    .weekdays
                    .iter()
                    .map(|n| (n - 1).to_string())
                    .collect::<Vec<_>>()
                    .join(","),
                Frequency::Weekdays => "1-5".into(),
                _ => "*".into(),
            };
            format!("{:02} {:02} * * {days}", self.minute, self.hour)
        } else {
            let label = if self.frequency == Frequency::Weekly {
                format!(
                    "周{}",
                    DAYS.iter()
                        .filter(|d| self.weekdays.contains(&d.0))
                        .map(|d| d.1)
                        .collect::<Vec<_>>()
                        .join("、")
                )
            } else {
                self.frequency.title().to_owned()
            };
            format!("{label} · {:02}:{:02}", self.hour, self.minute)
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: Uuid,
    pub project_path: PathBuf,
    pub name: String,
    pub prompt: String,
    pub schedule: Schedule,
    #[serde(default)]
    pub agent: Agent,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default = "enabled")]
    pub new_conversation: bool,
    #[serde(default)]
    pub notification: Notification,
    #[serde(default)]
    pub missed_run_behavior: Missed,
    #[serde(default)]
    pub is_paused: bool,
    pub completed_at: Option<f64>,
    #[serde(rename = "conversationID")]
    pub conversation_id: Option<String>,
    #[serde(default = "now")]
    pub created_at: f64,
    #[serde(default = "now")]
    updated_at: f64,
    last_scheduled_at: Option<f64>,
    #[serde(flatten)]
    extra: Metadata,
}
impl Task {
    pub fn new(project_path: PathBuf) -> Self {
        let at = now();
        Self {
            id: new_id(),
            project_path,
            name: String::new(),
            prompt: String::new(),
            schedule: Schedule::default(),
            agent: Agent::Codex,
            model: None,
            effort: None,
            new_conversation: true,
            notification: Notification::Important,
            missed_run_behavior: Missed::Skip,
            is_paused: false,
            completed_at: None,
            conversation_id: None,
            created_at: at,
            updated_at: at,
            last_scheduled_at: Some(at),
            extra: Metadata::new(),
        }
    }
    pub fn enabled(&self) -> bool {
        !self.is_paused && self.completed_at.is_none()
    }
    fn validate(&self) -> Result<()> {
        validate_root(&self.project_path)?;
        ensure!(
            !self.name.trim().is_empty() && self.name.chars().count() <= 120,
            "任务名称不能为空且最多 120 个字符。"
        );
        ensure!(
            !self.prompt.trim().is_empty() && self.prompt.len() <= 65536,
            "执行指令不能为空且最多 64 KB。"
        );
        ensure!(
            self.model
                .as_ref()
                .is_none_or(|s| s.len() <= 256 && !s.contains('\0') && !s.starts_with('-')),
            "模型名称无效。"
        );
        ensure!(
            self.conversation_id
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.len() <= 256 && !s.contains('\0')),
            "会话标识无效。"
        );
        self.schedule.validate()
    }
}
fn validate_root(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && path.to_str().is_some_and(|s| s.len() <= 4096
                && !s.contains('\0')
                && !s.split('/').any(|c| matches!(c, "." | ".."))),
        "请选择有效的项目。"
    );
    Ok(())
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    Scheduled,
    Manual,
    CatchUp,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Skipped,
}
impl Status {
    pub fn title(self) -> &'static str {
        match self {
            Self::Running => "执行中",
            Self::Succeeded => "已完成",
            Self::Failed => "执行失败",
            Self::Cancelled => "已停止",
            Self::Skipped => "已跳过",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: Uuid,
    #[serde(rename = "taskID")]
    pub task_id: Uuid,
    pub project_path: PathBuf,
    pub task_name: String,
    pub agent: Agent,
    pub trigger: Trigger,
    pub status: Status,
    pub scheduled_at: Option<f64>,
    pub started_at: f64,
    pub finished_at: Option<f64>,
    #[serde(rename = "conversationID")]
    pub conversation_id: Option<String>,
    pub summary: String,
    pub error: Option<String>,
    #[serde(flatten)]
    extra: Metadata,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    // Early GPUI builds wrote version 1 without its version field.
    #[serde(default = "version")]
    version: u8,
    pub tasks: Vec<Task>,
    pub runs: Vec<Run>,
    last_checked_at: Option<f64>,
    #[serde(flatten)]
    extra: Metadata,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            version: 1,
            tasks: vec![],
            runs: vec![],
            last_checked_at: None,
            extra: Metadata::new(),
        }
    }
}

#[derive(Debug)]
pub enum Command {
    Save(Box<Task>, bool),
    Toggle(Uuid),
    Delete(Uuid),
    Copy(Uuid),
    Start(Option<Uuid>),
    Stop(Uuid),
    Progress(Uuid, Option<String>, String),
    Finish(Uuid, Status, String),
    Shutdown,
}
pub enum Update {
    State(Arc<Snapshot>),
    Saved(Uuid),
    Problem(String),
    Launch(Uuid, Box<Task>),
    Stop(Uuid),
    Notify(Uuid, String),
}
impl Snapshot {
    fn load(dir: &Path) -> Result<Self> {
        let file = match File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(FILE))
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let info = file.metadata()?;
        ensure!(
            info.is_file() && info.len() <= MAX_BYTES as u64,
            "定时任务数据超过存储上限。"
        );
        let mut bytes = vec![];
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_BYTES, "定时任务数据超过存储上限。");
        let mut s: Self = serde_json::from_slice(&bytes)?;
        ensure!(s.version == 1, "定时任务数据版本暂不受支持。");
        ensure!(
            s.tasks.len() <= 100 && s.runs.len() <= 500,
            "定时任务或记录过多。"
        );
        let mut ids = HashSet::new();
        for t in &s.tasks {
            ensure!(ids.insert(t.id), "定时任务标识重复。");
            t.validate()?
        }
        ids.clear();
        for r in &s.runs {
            ensure!(ids.insert(r.id), "执行标识重复。");
            validate_root(&r.project_path)?;
        }
        s.tasks
            .sort_by(|a, b| b.created_at.total_cmp(&a.created_at));
        s.runs.sort_by(|a, b| b.started_at.total_cmp(&a.started_at));
        Ok(s)
    }
    fn persist(&self, dir: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self)?;
        ensure!(bytes.len() <= MAX_BYTES, "定时任务数据超过存储上限。");
        let tmp = dir.join(format!(".scheduled-{}", new_id()));
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| {
            out.write_all(&bytes)?;
            out.sync_all()?;
            std::fs::rename(&tmp, dir.join(FILE))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        Ok(result?)
    }
    pub fn task(&self, id: Uuid) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }
    pub fn run(&self, id: Uuid) -> Option<&Run> {
        self.runs.iter().find(|r| r.id == id)
    }
    pub fn running(&self, id: Uuid) -> Option<&Run> {
        self.runs
            .iter()
            .find(|r| r.task_id == id && r.status == Status::Running)
    }
    fn insert_run(
        &mut self,
        index: usize,
        trigger: Trigger,
        scheduled_at: Option<f64>,
        now: f64,
        skip: Option<&str>,
    ) {
        let t = &mut self.tasks[index];
        if let Some(date) = scheduled_at {
            t.last_scheduled_at = Some(date);
            if skip.is_some() && t.schedule.frequency == Frequency::Once {
                t.completed_at = Some(now)
            }
        }
        self.runs.insert(
            0,
            Run {
                id: new_id(),
                task_id: t.id,
                project_path: t.project_path.clone(),
                task_name: t.name.clone(),
                agent: t.agent,
                trigger,
                status: if skip.is_some() {
                    Status::Skipped
                } else {
                    Status::Running
                },
                scheduled_at,
                started_at: now,
                finished_at: skip.map(|_| now),
                conversation_id: None,
                summary: skip.unwrap_or("等待执行").into(),
                error: None,
                extra: Metadata::new(),
            },
        );
        if self.runs.len() > 500
            && let Some(i) = self.runs.iter().rposition(|r| r.status != Status::Running)
        {
            self.runs.remove(i);
        }
    }
    fn finish(&mut self, id: Uuid, status: Status, msg: &str, at: f64) {
        let Some(r) = self
            .runs
            .iter_mut()
            .find(|r| r.id == id && r.status == Status::Running)
        else {
            return;
        };
        r.finished_at = Some(at);
        r.status = status;
        r.summary = msg.chars().take(6000).collect();
        r.error = (status == Status::Failed).then(|| msg.chars().take(4000).collect());
        if r.trigger != Trigger::Manual
            && let Some(t) = self.tasks.iter_mut().find(|t| t.id == r.task_id)
            && t.schedule.frequency == Frequency::Once
        {
            t.completed_at = Some(at);
        }
    }
    fn end_all(&mut self, status: Status, msg: &str, at: f64) -> bool {
        let ids = self
            .runs
            .iter()
            .filter(|r| r.status == Status::Running)
            .map(|r| r.id)
            .collect::<Vec<_>>();
        for &id in &ids {
            self.finish(id, status, msg, at)
        }
        !ids.is_empty()
    }
    fn check(&mut self, previous: f64, at: f64, startup: bool) -> bool {
        let gap = startup || at - previous > 30.;
        let mut changed = false;
        for index in 0..self.tasks.len() {
            let t = &self.tasks[index];
            if !t.enabled() {
                continue;
            }
            let cursor = previous
                .max(t.created_at)
                .max(t.last_scheduled_at.unwrap_or(t.created_at));
            let Some(when) = t
                .schedule
                .occurrence(at, false)
                .filter(|time| *time > cursor)
            else {
                continue;
            };
            let missed = gap && t.missed_run_behavior == Missed::Skip;
            let trigger = if gap && !missed {
                Trigger::CatchUp
            } else {
                Trigger::Scheduled
            };
            let skip = if self.running(t.id).is_some() {
                Some("上次执行尚未结束，已跳过本次。")
            } else if missed {
                Some("应用未运行或 Mac 处于休眠，已按设置跳过。")
            } else {
                None
            };
            self.insert_run(index, trigger, Some(when), at, skip);
            changed = true;
        }
        self.last_checked_at = Some(at);
        changed
    }
    fn apply(&mut self, cmd: Command, at: f64) -> Result<Option<Update>> {
        let index = |id| {
            self.tasks
                .iter()
                .position(|t| t.id == id)
                .context("找不到定时任务。")
        };
        match cmd {
            Command::Save(mut task, creating) => {
                task.name = task.name.trim().into();
                task.prompt = task.prompt.trim().into();
                task.model = task
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                task.validate()?;
                ensure!(
                    task.schedule.frequency != Frequency::Once
                        || task.schedule.once_date.is_some_and(|t| t > at),
                    "执行时间需要晚于当前时间。"
                );
                task.project_path = task
                    .project_path
                    .canonicalize()
                    .context("项目目录不存在，请重新选择项目。")?;
                ensure!(
                    task.project_path.is_dir(),
                    "项目目录不存在，请重新选择项目。"
                );
                let id = task.id;
                ensure!(
                    self.running(id).is_none(),
                    "请等待执行结束或停止后再编辑任务。"
                );
                task.updated_at = at;
                task.last_scheduled_at = Some(at);
                task.completed_at = None;
                if creating {
                    ensure!(self.tasks.len() < 100, "最多可保存 100 个定时任务。");
                    ensure!(self.task(id).is_none(), "任务已存在。");
                    task.created_at = at;
                    self.tasks.insert(0, *task)
                } else {
                    let i = index(id)?;
                    let old = &self.tasks[i];
                    task.created_at = old.created_at;
                    task.conversation_id =
                        if task.project_path == old.project_path && task.agent == old.agent {
                            old.conversation_id.clone()
                        } else {
                            None
                        };
                    self.tasks[i] = *task;
                }
                return Ok(Some(Update::Saved(id)));
            }
            Command::Toggle(id) => {
                let i = index(id)?;
                let t = &mut self.tasks[i];
                ensure!(t.completed_at.is_none(), "此任务已完成。");
                t.is_paused = !t.is_paused;
                t.last_scheduled_at = Some(at);
                t.updated_at = at;
            }
            Command::Delete(id) => {
                ensure!(self.running(id).is_none(), "请先停止正在执行的任务。");
                self.tasks.remove(index(id)?);
            }
            Command::Copy(id) => {
                let mut task = self.tasks[index(id)?].clone();
                task.id = new_id();
                task.name = format!("{} 副本", task.name.chars().take(115).collect::<String>());
                task.is_paused = true;
                task.conversation_id = None;
                if task.schedule.frequency == Frequency::Once
                    && task.schedule.once_date.is_none_or(|t| t <= at)
                {
                    let date =
                        local_time(at + 3600., &task.schedule.zone()?).context("执行日期无效。")?;
                    task.schedule.hour = date.hour();
                    task.schedule.minute = date.minute();
                    task.schedule.once_date = Some((date.timestamp().as_second() - EPOCH) as f64);
                }
                return self.apply(Command::Save(Box::new(task), true), at);
            }
            Command::Start(id) => {
                if let Some(id) = id {
                    index(id)?;
                    ensure!(self.running(id).is_none(), "该任务已有执行正在运行。");
                }
                for i in (0..self.tasks.len()).rev() {
                    let t = &self.tasks[i];
                    if id.map_or(t.enabled(), |id| id == t.id) && self.running(t.id).is_none() {
                        self.insert_run(i, Trigger::Manual, None, at, None)
                    }
                }
            }
            Command::Progress(id, thread, msg) => {
                let Some(run) = self
                    .runs
                    .iter_mut()
                    .find(|r| r.id == id && r.status == Status::Running)
                else {
                    return Ok(None);
                };
                run.summary = msg.chars().take(6000).collect();
                if let Some(thread) = thread {
                    ensure!(
                        !thread.is_empty() && thread.len() <= 256 && !thread.contains('\0'),
                        "会话标识无效。"
                    );
                    run.conversation_id = Some(thread.clone());
                    if let Some(task) = self.tasks.iter_mut().find(|t| t.id == run.task_id) {
                        task.conversation_id = Some(thread)
                    }
                }
            }
            Command::Finish(id, status, msg) => {
                self.finish(id, status, &msg, at);
            }
            Command::Stop(id) => {
                self.finish(id, Status::Cancelled, "执行已停止。", at);
            }
            Command::Shutdown => {
                self.end_all(Status::Cancelled, "应用退出，执行已停止。", at);
            }
        }
        Ok(None)
    }
}

pub struct Worker {
    pub tx: mpsc::SyncSender<Command>,
    thread: std::thread::JoinHandle<()>,
}
impl Worker {
    pub fn start(dir: PathBuf) -> Result<(Self, async_channel::Receiver<Update>)> {
        let (tx, rx) = mpsc::sync_channel(64);
        let (sink, events) = async_channel::bounded(16);
        let thread = std::thread::Builder::new()
            .name("nullwave-schedule".into())
            .spawn(move || {
                if let Err(e) = worker(&dir, rx, &sink) {
                    let _ = sink.send_blocking(Update::Problem(format!(
                        "无法加载定时任务，原有数据已保留。{e:#}"
                    )));
                }
            })?;
        Ok((Self { tx, thread }, events))
    }
    pub fn shutdown(self) {
        let _ = self.tx.send(Command::Shutdown);
        let _ = self.thread.join();
    }
}
fn worker(
    dir: &Path,
    rx: mpsc::Receiver<Command>,
    sink: &async_channel::Sender<Update>,
) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(".scheduled-tasks.lock"))?;
    rustix::fs::flock(&lock, rustix::fs::FlockOperation::NonBlockingLockExclusive)
        .context("另一个工作台正在管理定时任务。")?;
    let mut state = Arc::new(Snapshot::load(dir)?);
    let mut previous = state.last_checked_at.unwrap_or_else(now);
    let mut last_save = Instant::now();
    let mut tick = Instant::now();
    let mut first = true;
    let mut active = HashSet::new();
    let send = |update| {
        sink.send_blocking(update)
            .map_err(|_| anyhow::anyhow!("工作台已关闭"))
    };
    loop {
        let cmd = if Instant::now() >= tick {
            None
        } else {
            match rx.recv_timeout(tick.saturating_duration_since(Instant::now())) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(_) => Some(Command::Shutdown),
            }
        };
        let at = now();
        let mut update = None;
        let mut changed = true;
        let quitting = matches!(cmd, Some(Command::Shutdown));
        // The main thread only sees immutable snapshots. Roll back failed edits
        // and never dispatch a task from a snapshot that did not reach disk.
        let mut next = state.clone();
        if let Some(command) = cmd {
            if let Command::Stop(id) = command
                && active.contains(&id)
            {
                send(Update::Stop(id))?;
                continue;
            }
            let notification = match &command {
                Command::Finish(id, status, msg) if active.contains(id) => state
                    .run(*id)
                    .and_then(|r| state.task(r.task_id))
                    .filter(|t| t.notification == Notification::Always || *status == Status::Failed)
                    .map(|t| Update::Notify(t.id, msg.clone())),
                Command::Progress(id, _, msg) if msg.starts_with("等待授权") => state
                    .run(*id)
                    .map(|r| Update::Notify(r.task_id, msg.clone())),
                _ => None,
            };
            match Arc::make_mut(&mut next).apply(command, at) {
                Ok(event) => update = event.or(notification),
                Err(e) => {
                    send(Update::Problem(e.to_string()))?;
                    continue;
                }
            }
        } else {
            tick = Instant::now() + Duration::from_secs(2);
            let startup = first;
            first = false;
            let s = Arc::make_mut(&mut next);
            let recover = startup
                && s.end_all(
                    Status::Failed,
                    "上次执行因应用退出而中断，请查看会话后重试。",
                    at,
                );
            changed = s.check(previous, at, startup) || recover;
            previous = at;
            if !changed && (last_save.elapsed() < Duration::from_secs(60) || s.tasks.is_empty()) {
                if startup {
                    send(Update::State(state.clone()))?
                }
                continue;
            }
        }
        if !next.tasks.is_empty() || !next.runs.is_empty() || !state.tasks.is_empty() {
            if let Err(e) = next.persist(dir) {
                if quitting {
                    return Err(e);
                }
                send(Update::Problem(format!("定时任务保存失败。{e}")))?;
                // A failed completion write must not dispatch the same agent twice.
                if first
                    || !active.is_empty()
                    || state.runs.iter().any(|r| r.status == Status::Running)
                {
                    return Err(e);
                }
                continue;
            }
            last_save = Instant::now();
        }
        if quitting {
            return Ok(());
        }
        state = next;
        active.retain(|id| state.run(*id).is_some_and(|r| r.status == Status::Running));
        if changed {
            send(Update::State(state.clone()))?;
        }
        if let Some(event) = update {
            send(event)?;
        }
        for run in state
            .runs
            .iter()
            .rev()
            .filter(|r| r.status == Status::Running)
        {
            if active.len() >= 2 {
                break;
            }
            if active.contains(&run.id) {
                continue;
            }
            let Some(task) = state.task(run.task_id) else {
                continue;
            };
            active.insert(run.id);
            send(Update::Launch(run.id, Box::new(task.clone())))?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    fn stamp(text: &str) -> f64 {
        (text.parse::<Timestamp>().unwrap().as_second() - EPOCH) as f64
    }
    fn sample(dir: &Path, at: f64) -> Task {
        let mut t = Task::new(dir.to_owned());
        t.name = "测试".into();
        t.prompt = "检查".into();
        t.schedule.time_zone_identifier = "Asia/Shanghai".into();
        t.created_at = at;
        t.last_scheduled_at = Some(at);
        t
    }
    #[test]
    fn wall_clock_recurrence_and_dst() {
        let mut s = Schedule {
            time_zone_identifier: "Asia/Shanghai".into(),
            frequency: Frequency::Weekdays,
            ..Default::default()
        };
        assert_eq!(
            s.next(stamp("2026-12-25T01:00:00Z")),
            Some(stamp("2026-12-28T01:00:00Z"))
        );
        s.frequency = Frequency::Weekly;
        s.weekdays = BTreeSet::from([1, 2, 5]);
        assert_eq!(s.description(true), "00 09 * * 0,1,4");
        assert_eq!(
            s.next(stamp("2026-12-25T01:00:00Z")),
            Some(stamp("2026-12-27T01:00:00Z"))
        );
        s.time_zone_identifier = "America/New_York".into();
        s.frequency = Frequency::Daily;
        s.hour = 2;
        s.minute = 30;
        assert_eq!(
            s.next(stamp("2026-03-08T05:00:00Z")),
            Some(stamp("2026-03-08T07:00:00Z"))
        );
        s.hour = 1;
        assert_eq!(
            s.next(stamp("2026-11-01T04:00:00Z")),
            Some(stamp("2026-11-01T05:30:00Z"))
        );
        assert_eq!(
            s.next(stamp("2026-11-01T05:30:00Z")),
            Some(stamp("2026-11-02T06:30:00Z"))
        );
    }
    #[test]
    fn recovers_only_on_startup_and_deduplicates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let at = stamp("2026-12-23T01:00:00Z");
        let mut s = Snapshot::default();
        s.tasks.push(sample(dir.path(), at - 100.));
        let id = s.tasks[0].id;
        assert!(s.check(at - 1., at, false));
        let run = s.runs[0].id;
        assert!(!s.check(at - 1., at + 1., false));
        assert!(!s.check(at, at + 2., false));
        assert_eq!(s.running(id).unwrap().id, run);
        assert!(s.apply(Command::Start(Some(id)), at).is_err());
        assert!(s.apply(Command::Delete(id), at).is_err());
        s.apply(
            Command::Progress(run, Some("thread".into()), "正在执行".into()),
            at,
        )?;
        s.tasks[0].missed_run_behavior = Missed::CatchUp;
        assert!(s.check(at, at + 86400., false));
        assert_eq!(s.runs[0].status, Status::Skipped);
        assert!(s.end_all(Status::Failed, "中断", at + 86401.));
        assert!(s.check(at + 86401., at + 10. * 86400. + 3600., true));
        assert_eq!(s.runs.len(), 3);
        assert_eq!(s.runs[0].trigger, Trigger::CatchUp);
        assert_eq!(s.runs[0].scheduled_at, Some(at + 10. * 86400.));
        assert_eq!(
            s.run(run).unwrap().conversation_id.as_deref(),
            Some("thread")
        );
        assert_eq!(
            s.task(id).unwrap().conversation_id.as_deref(),
            Some("thread")
        );
        Ok(())
    }
    #[test]
    fn once_manual_does_not_consume_schedule_and_skips_are_final() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let at = now();
        let mut t = sample(dir.path(), at - 100.);
        let id = t.id;
        t.schedule.frequency = Frequency::Once;
        t.schedule.once_date = Some(at);
        let mut s = Snapshot::default();
        s.tasks.push(t);
        s.apply(Command::Start(Some(id)), at - 90.)?;
        s.finish(s.runs[0].id, Status::Succeeded, "手工完成", at - 80.);
        assert!(s.tasks[0].enabled());
        assert!(s.check(at - 60., at + 10., true));
        assert_eq!(s.runs[0].status, Status::Skipped);
        assert!(!s.tasks[0].enabled());
        s.apply(Command::Copy(id), at + 60.)?;
        assert!(s.tasks[0].is_paused);
        assert!(s.tasks[0].schedule.once_date.unwrap() > at + 60.);
        s.apply(Command::Delete(id), at + 60.)?;
        assert_eq!(s.runs.len(), 2);
        Ok(())
    }
    #[test]
    fn swift_json_compatibility_and_validation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join(FILE);
        let t = sample(dir.path(), now());
        let mut data = json!({"version":1,"tasks":[t],"runs":[],"extra":9});
        data["tasks"][0]["extension"] = json!(7);
        data["tasks"][0]["schedule"]["extra"] = json!(true);
        std::fs::write(&file, serde_json::to_vec(&data)?)?;
        let mut s = Snapshot::load(dir.path())?;
        s.apply(Command::Start(Some(t.id)), now())?;
        let run = s.runs[0].id;
        s.apply(
            Command::Progress(run, Some("abc".into()), "执行中".into()),
            now(),
        )?;
        s.finish(run, Status::Succeeded, &"好".repeat(7000), now());
        s.persist(dir.path())?;
        let saved: Value = serde_json::from_slice(&std::fs::read(&file)?)?;
        assert_eq!(saved["runs"][0]["taskID"], t.id.to_string());
        assert_eq!(saved["tasks"][0]["conversationID"], "abc");
        assert_eq!(saved["extra"], 9);
        assert_eq!(saved["tasks"][0]["extension"], 7);
        assert_eq!(saved["tasks"][0]["schedule"]["extra"], true);
        assert_eq!(
            Snapshot::load(dir.path())?.runs[0].summary.chars().count(),
            6000
        );
        for (key, value) in [
            ("projectPath", json!("/tmp/../dir")),
            ("prompt", json!("a".repeat(65537))),
            ("agent", json!("unavailable")),
        ] {
            let mut bad = data.clone();
            bad["tasks"][0][key] = value;
            let bytes = serde_json::to_vec(&bad)?;
            std::fs::write(&file, &bytes)?;
            assert!(Snapshot::load(dir.path()).is_err());
            assert_eq!(std::fs::read(&file)?, bytes);
        }
        data["tasks"] = json!([t, t]);
        std::fs::write(&file, serde_json::to_vec(&data)?)?;
        assert!(Snapshot::load(dir.path()).is_err());
        std::fs::remove_file(&file)?;
        std::os::unix::fs::symlink("/dev/null", &file)?;
        assert!(Snapshot::load(dir.path()).is_err());
        Ok(())
    }
    #[test]
    fn worker_persists_before_dispatch_queues_and_stops() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let at = now();
        let mut initial = Snapshot::default();
        for _ in 0..4 {
            initial.tasks.push(sample(dir.path(), at));
        }
        initial.persist(dir.path())?;
        let (worker, events) = Worker::start(dir.path().to_owned())?;
        let read = || {
            let start = Instant::now();
            loop {
                if let Ok(e) = events.try_recv() {
                    return e;
                }
                assert!(start.elapsed() < Duration::from_secs(4), "等待调度器超时");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        assert!(matches!(read(), Update::State(_)));
        worker.tx.send(Command::Start(None)).unwrap();
        let Update::State(state) = read() else {
            panic!()
        };
        assert_eq!(state.runs.len(), 4);
        let Update::Launch(first, _) = read() else {
            panic!()
        };
        let Update::Launch(second, _) = read() else {
            panic!()
        };
        assert_ne!(first, second);
        assert_eq!(
            Snapshot::load(dir.path())?.run(first).unwrap().status,
            Status::Running
        );
        let queued = state.runs.first().unwrap().id;
        assert!(queued != first && queued != second);
        worker.tx.send(Command::Stop(queued)).unwrap();
        let Update::State(state) = read() else {
            panic!()
        };
        assert_eq!(state.run(queued).unwrap().status, Status::Cancelled);
        worker.tx.send(Command::Stop(first)).unwrap();
        assert!(matches!(read(),Update::Stop(id) if id==first));
        worker
            .tx
            .send(Command::Finish(first, Status::Cancelled, "已停止".into()))
            .unwrap();
        assert!(matches!(read(), Update::State(_)));
        assert!(matches!(read(),Update::Launch(id,_) if ![queued,first,second].contains(&id)));
        worker.shutdown();
        let saved = Snapshot::load(dir.path())?;
        assert!(saved.runs.iter().all(|r| r.status == Status::Cancelled));
        Ok(())
    }
}

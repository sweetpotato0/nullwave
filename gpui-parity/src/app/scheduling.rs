use super::schedule::{self, Command, Frequency, Notification, Snapshot, Status, Task, Update};
use super::*;
use jiff::{civil::Date, tz::TimeZone};
use objc2_foundation::{NSBundle, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
    UNUserNotificationCenter,
};
use std::collections::{BTreeSet, HashMap};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Scope,
    Project,
    Frequency,
    Agent,
    Hour,
    Minute,
    Zone,
    Effort,
    Notification,
    Missed,
    Task(Uuid),
    Run(Uuid),
}
pub(super) struct EditorForm {
    pub task: Task,
    pub creating: bool,
    pub date: Date,
    pub advanced: bool,
    pub saving: bool,
}
impl EditorForm {
    pub fn draft(&self) -> Task {
        let mut task = self.task.clone();
        if task.schedule.frequency == Frequency::Once {
            task.schedule.once_date = task
                .schedule
                .zone()
                .ok()
                .and_then(|z| task.schedule.instant(self.date, &z));
        }
        task
    }
}
#[derive(Default)]
pub(super) struct ScheduleUI {
    pub data: Arc<Snapshot>,
    pub scope: Option<PathBuf>,
    pub form: Option<EditorForm>,
    pub detail: Option<Uuid>,
    pub deleting: Option<Uuid>,
    pub menu: Option<(Menu, f32, f32)>,
    pub problem: String,
    pub zones: Vec<String>,
    pub selected: Option<Uuid>,
    active: HashMap<Uuid, Execution>,
    pub scratch: Option<tempfile::TempDir>,
}
struct Execution {
    run_id: Uuid,
    temporary: bool,
    started: bool,
}
impl ScheduleUI {
    pub fn owns_slot(&self, slot: Uuid) -> bool {
        self.active.contains_key(&slot)
    }
    pub fn close(&mut self) {
        self.form = None;
        self.detail = None;
        self.deleting = None;
        self.menu = None;
    }
    pub fn dismiss(&mut self) -> bool {
        self.menu.take().is_some()
            || self.deleting.take().is_some()
            || self.form.take().is_some()
            || self.detail.take().is_some()
    }
    pub fn observe(&mut self, id: Uuid, event: &chat::Event, chat: &Chat) -> Option<Command> {
        use chat::Event;
        let exec = self.active.get_mut(&id)?;
        let run = exec.run_id;
        match event {
            Event::Ready(thread) => Some(Command::Progress(
                run,
                Some(thread.clone()),
                "正在执行指令".into(),
            )),
            Event::Started(_) => {
                exec.started = true;
                Some(Command::Progress(
                    run,
                    chat.id.clone(),
                    "正在执行指令".into(),
                ))
            }
            Event::Approval(..) | Event::Input(_) => Some(Command::Progress(
                run,
                None,
                "等待授权或补充信息，请打开会话处理。".into(),
            )),
            Event::ApprovalCancelled => Some(Command::Progress(run, None, "正在执行指令".into())),
            Event::Done if !exec.started => None,
            Event::Done | Event::Cancelled | Event::Error(_) | Event::Closed => {
                let (status, text) = if chat.stopping || matches!(event, Event::Cancelled) {
                    (Status::Cancelled, "执行已停止。".into())
                } else if let Event::Error(error) = event {
                    (Status::Failed, error.chars().take(4000).collect())
                } else if matches!(event, Event::Closed) {
                    (Status::Failed, "执行连接已结束。".into())
                } else {
                    let answer = chat
                        .messages
                        .iter()
                        .rev()
                        .take_while(|(role, _)| role != "你")
                        .find(|(role, _)| matches!(role.as_str(), "Codex" | "Claude Code"));
                    (
                        Status::Succeeded,
                        answer
                            .map(|(_, text)| text.chars().take(6000).collect())
                            .unwrap_or_else(|| "执行已完成，请打开会话查看详情。".into()),
                    )
                };
                Some(Command::Finish(run, status, text))
            }
            _ => None,
        }
    }
}
impl NullwaveApp {
    pub(super) fn schedule_paths(&self) -> BTreeSet<PathBuf> {
        self.projects
            .iter()
            .map(|p| p.root.clone())
            .chain(
                self.schedule
                    .data
                    .tasks
                    .iter()
                    .map(|t| t.project_path.clone()),
            )
            .collect()
    }
    pub(super) fn edit_schedule(&mut self, id: Option<Uuid>) {
        let task = if let Some(id) = id {
            let Some(t) = self.schedule.data.task(id) else {
                return;
            };
            if self.schedule.data.running(id).is_some() {
                return;
            }
            t.clone()
        } else {
            let Some(path) = self
                .schedule
                .scope
                .clone()
                .or_else(|| self.project().map(|p| p.root.clone()))
                .or_else(|| self.schedule_paths().into_iter().next())
            else {
                self.schedule.problem = "请先打开一个项目".into();
                return;
            };
            Task::new(path)
        };
        let zone = task.schedule.zone().unwrap_or(TimeZone::UTC);
        let date = schedule::local_time(
            task.schedule
                .once_date
                .unwrap_or_else(|| schedule::now() + 86400.),
            &zone,
        )
        .map(|t| t.date())
        .unwrap_or_else(|| jiff::Zoned::now().date());
        self.schedule.close();
        self.schedule.problem.clear();
        self.schedule.form = Some(EditorForm {
            task,
            creating: id.is_none(),
            date,
            advanced: false,
            saving: false,
        });
        self.focus(Field::ScheduleName);
    }
    pub(super) fn save_schedule(&mut self) {
        let Some(form) = &mut self.schedule.form else {
            return;
        };
        if form.saving {
            return;
        }
        form.saving = true;
        let cmd = Command::Save(Box::new(form.draft()), form.creating);
        self.schedule_command(cmd);
    }
    pub(super) fn schedule_command(&mut self, cmd: Command) {
        self.schedule.problem.clear();
        if !self
            .scheduler
            .as_ref()
            .is_some_and(|w| w.tx.try_send(cmd).is_ok())
        {
            if let Some(form) = &mut self.schedule.form {
                form.saving = false;
            }
            self.schedule.problem = "调度器不可用或请求过多，请稍后重试。".into();
        }
    }
    pub(super) fn start_scheduler(&mut self, cx: &mut Context<Self>) {
        let data = self.data.clone();
        let isolated = self.isolated;
        let task = cx.background_spawn(async move {
            let temp = if isolated {
                Some(tempfile::tempdir()?)
            } else {
                None
            };
            let path = data
                .or_else(|| temp.as_ref().map(|d| d.path().to_owned()))
                .ok_or_else(|| anyhow::anyhow!("工作区不可用"))?;
            let (worker, events) = schedule::Worker::start(path)?;
            let zones = jiff::tz::db().available().map(|s| s.to_string()).collect();
            Ok::<_, anyhow::Error>((temp, worker, events, zones))
        });
        cx.spawn(async move |this, cx| {
            let (temp, worker, events, zones) = match task.await {
                Ok(v) => v,
                Err(e) => {
                    let _ = this.update(cx, |app, cx| {
                        app.schedule.problem = e.to_string();
                        cx.notify()
                    });
                    return;
                }
            };
            if this
                .update(cx, |app, cx| {
                    app.schedule.scratch = temp;
                    app.scheduler = Some(worker);
                    app.schedule.zones = zones;
                    cx.notify()
                })
                .is_err()
            {
                return;
            }
            while let Ok(event) = events.recv().await {
                if this
                    .update(cx, |app, cx| {
                        match event {
                            Update::Problem(e) => {
                                app.schedule.problem = e;
                                if let Some(form) = &mut app.schedule.form {
                                    form.saving = false;
                                }
                            }
                            Update::State(state) => {
                                app.schedule.data = state;
                                app.release_scheduled();
                            }
                            Update::Saved(id) => {
                                if !app.isolated
                                    && app
                                        .schedule
                                        .data
                                        .task(id)
                                        .is_some_and(|t| t.notification != Notification::Never)
                                {
                                    request_notifications();
                                }
                                if app.schedule.form.as_ref().is_some_and(|f| f.task.id == id) {
                                    app.schedule.close();
                                    app.focus(Field::None);
                                    app.schedule_tab = ScheduleTab::Tasks;
                                }
                                app.schedule.selected = Some(id);
                            }
                            Update::Launch(id, task) => app.launch_schedule(id, *task, cx),
                            Update::Stop(id) => {
                                if let Some(slot) = app
                                    .schedule
                                    .active
                                    .iter()
                                    .find_map(|(slot, e)| (e.run_id == id).then_some(*slot))
                                    && let Err(e) = app.request_slot(slot, Some(Request::Stop), cx)
                                {
                                    app.schedule.problem = e.to_string()
                                }
                            }
                            Update::Notify(id, body) => {
                                if !app.isolated
                                    && let Some(t) = app.schedule.data.task(id)
                                {
                                    notify(t, &body)
                                }
                            }
                        }
                        cx.notify()
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }
    fn release_scheduled(&mut self) {
        let data = &self.schedule.data;
        self.schedule.active.retain(|&slot, e| {
            if data
                .run(e.run_id)
                .is_some_and(|r| r.status == Status::Running)
            {
                return true;
            }
            if e.temporary
                && let Some(p) = self.projects.iter_mut().find(|p| p.slot(slot).is_some())
                && p.selected != Some(slot)
            {
                p.slots.retain(|s| {
                    s.id != slot || matches!(&s.kind,Kind::Chat(c) if !c.draft.is_empty())
                });
            }
            false
        });
    }
    fn project_for_schedule(&mut self, root: PathBuf) -> usize {
        if let Some(i) = self.projects.iter().position(|p| p.root == root) {
            return i;
        }
        let project = if let Some(i) = self.archives.iter().position(|p| p.path == root) {
            Project::restore(self.archives.remove(i))
        } else {
            Project::new(root)
        };
        self.projects.push(project);
        self.projects.len() - 1
    }
    fn launch_schedule(&mut self, run: Uuid, task: Task, cx: &mut Context<Self>) {
        let i = self.project_for_schedule(task.project_path);
        let project = &mut self.projects[i];
        let resume = if task.new_conversation {
            None
        } else {
            task.conversation_id
        };
        let existing=resume.as_ref().and_then(|id|project.slots.iter().find(|s|matches!(&s.kind,Kind::Chat(c) if c.agent==task.agent && c.id.as_ref()==Some(id))));
        let temporary = existing.is_none();
        let id = if let Some(s) = existing {
            if matches!(&s.kind,Kind::Chat(c) if c.busy || c.pending.is_some() || !c.draft.is_empty())
                || self.schedule.active.contains_key(&s.id)
            {
                self.schedule_command(Command::Finish(
                    run,
                    Status::Skipped,
                    "关联会话正在被使用，本次执行已跳过。".into(),
                ));
                return;
            }
            s.id
        } else {
            let slot = Slot::new(Kind::Chat(Chat {
                id: resume,
                agent: task.agent,
                title: format!("定时 · {}", task.name),
                ..Default::default()
            }));
            let id = slot.id;
            project.slots.push(slot);
            id
        };
        self.schedule.active.insert(
            id,
            Execution {
                run_id: run,
                temporary,
                started: false,
            },
        );
        self.schedule_command(Command::Progress(
            run,
            None,
            format!("正在连接 {}", task.agent.title()),
        ));
        if let Err(e) = self.request_slot(
            id,
            Some(Request::Scheduled(task.prompt, task.model, task.effort)),
            cx,
        ) {
            self.schedule_command(Command::Finish(run, Status::Failed, e.to_string()));
        }
    }
    pub(super) fn open_execution(&mut self, run: Uuid, cx: &mut Context<Self>) {
        let Some(r) = self.schedule.data.run(run).cloned() else {
            return;
        };
        let Some(thread) = r.conversation_id else {
            return;
        };
        let i = self.project_for_schedule(r.project_path);
        let p = &mut self.projects[i];
        let id = if let Some(s) = p.slots.iter().find(
            |s| matches!(&s.kind,Kind::Chat(c) if c.id.as_ref()==Some(&thread) && c.agent==r.agent),
        ) {
            s.id
        } else {
            let slot = Slot::new(Kind::Chat(Chat {
                agent: r.agent,
                id: Some(thread),
                title: format!("定时 · {}", r.task_name),
                ..Default::default()
            }));
            let id = slot.id;
            p.slots.push(slot);
            id
        };
        self.schedule.close();
        self.select(i, cx);
        self.activate(id, cx)
    }
}
fn request_notifications() {
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let callback =
        block2::RcBlock::new(|_: objc2::runtime::Bool, _: *mut objc2_foundation::NSError| {});
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &callback,
        );
}
fn notify(task: &Task, body: &str) {
    if task.notification == Notification::Never
        || NSBundle::mainBundle().bundleIdentifier().is_none()
    {
        return;
    }
    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&task.name));
    content.setSubtitle(&NSString::from_str(
        &task
            .project_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
    ));
    content.setBody(&NSString::from_str(
        &body.chars().take(180).collect::<String>(),
    ));
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &NSString::from_str(&Uuid::new_v4().to_string()),
        &content,
        None,
    );
    UNUserNotificationCenter::currentNotificationCenter()
        .addNotificationRequest_withCompletionHandler(&request, None);
}

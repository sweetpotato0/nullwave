//! Resolve the sidebar target again when an operation completes. Row numbers
//! change when discovery prepends history or a project is removed.
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum EntryId {
    Live(Uuid),
    Saved(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub project: Uuid,
    pub entry: EntryId,
}

#[derive(Default)]
pub(super) struct Menu {
    pub target: Option<Target>,
    pub at: (f32, f32),
    pub reviews: bool,
    pub name: String,
    pub problem: String,
    pub saving: bool,
    pub naming: Naming,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Naming {
    #[default]
    Session,
    NewGroup,
    RenameGroup(Uuid),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    NewGroup,
    RenameGroup,
    Ungroup,
    Rename,
    Prompts,
    CopyId,
    Reviews,
    Review(usize, bool),
    Handoff,
    Split,
    Archive,
    Close,
}

impl Slot {
    pub(super) fn conversation_id(&self) -> Option<&str> {
        match &self.kind {
            Kind::Chat(c) => c.id.as_deref(),
            Kind::Cli(tool, _) => {
                let metadata = &self.terminal_spec.as_ref()?.metadata;
                let key = match tool {
                    0 => "codexSessionID",
                    1 => "claudeSessionID",
                    3 => "kimiSessionID",
                    5 => "antigravitySessionID",
                    _ => return None,
                };
                metadata.get(key)?.as_str().filter(|s| !s.is_empty())
            }
        }
    }
    fn set_name(&mut self, name: String) {
        match &mut self.kind {
            Kind::Chat(c) => c.title = name,
            Kind::Cli(tool, _) => {
                self.terminal_spec
                    .get_or_insert_with(|| store::Tab {
                        id: self.id.to_string(),
                        tool: TOOLS[*tool].0.into(),
                        name: None,
                        metadata: Default::default(),
                    })
                    .name = Some(name);
            }
        }
    }
    pub(super) fn can_remove(&self) -> bool {
        match &self.kind {
            Kind::Chat(chat) => {
                !chat.busy
                    && chat.switching.is_none()
                    && !chat.has_draft()
                    && chat.awaiting.is_none()
                    && chat.pending.is_none()
                    && chat.questions.is_empty()
            }
            Kind::Cli(_, Some(t)) if t.exit.is_none() => {
                !t.draft
                    && !matches!(
                        t.activity(),
                        activity::Activity::Running
                            | activity::Activity::Approval
                            | activity::Activity::Response
                    )
            }
            _ => true,
        }
    }
}

impl Target {
    pub fn locate(&self, projects: &[Project]) -> Option<usize> {
        projects
            .iter()
            .position(|p| p.instance == self.project && self.title(p).is_some())
    }
    fn title<'a>(&self, p: &'a Project) -> Option<&'a str> {
        match &self.entry {
            EntryId::Live(id) => Some(p.slot(*id)?.label()),
            EntryId::Saved(id) => Some(&p.history.iter().find(|r| &r.id == id)?.title),
        }
    }
    pub fn slot<'a>(&self, p: &'a Project) -> Option<&'a Slot> {
        match &self.entry {
            EntryId::Live(id) => p.slot(*id),
            EntryId::Saved(id) => p
                .slots
                .iter()
                .find(|s| matches!(&s.kind, Kind::Chat(c) if c.id.as_ref()==Some(id))),
        }
    }
    fn native_id(&self, p: &Project) -> Option<String> {
        match &self.entry {
            EntryId::Saved(id) => Some(id.clone()),
            EntryId::Live(id) => match &p.slot(*id)?.kind {
                Kind::Chat(c) if c.agent == schedule::Agent::Codex => c.id.clone(),
                _ => None,
            },
        }
    }
    fn apply_title(&self, p: &mut Project, thread: Option<&str>, name: &str) -> bool {
        if p.instance != self.project
            || self.title(p).is_none()
            || self.native_id(p).as_deref() != thread
        {
            return false;
        }
        if let Some(id) = self.slot(p).map(|s| s.id) {
            p.slot_mut(id).unwrap().set_name(name.to_owned());
        }
        if let Some(thread) = thread {
            for h in p
                .history
                .iter_mut()
                .chain(p.retained.history_index.iter_mut().flatten())
            {
                if h.id == thread {
                    h.title = name.to_owned()
                }
            }
        }
        true
    }
}

impl Project {
    pub(super) fn archive_entry(&mut self, id: Uuid) -> Result<()> {
        let index = self
            .slots
            .iter()
            .position(|s| s.id == id)
            .ok_or_else(|| anyhow::anyhow!("会话已关闭"))?;
        let slot = &self.slots[index];
        ensure!(slot.can_remove(), "请先停止任务或处理草稿");
        match &slot.kind {
            Kind::Chat(chat) => {
                let key = slot.key();
                let mut row = self
                    .history
                    .iter()
                    .find(|r| r.id == key)
                    .cloned()
                    .unwrap_or_else(|| History {
                        id: key.clone(),
                        title: slot.label().to_owned(),
                        ..Default::default()
                    });
                if chat.id.is_none() {
                    ensure!(chat.messages.is_empty(), "会话尚未保存，请先保留消息记录");
                    row.metadata.insert("gpuiEmptyComposer".into(), json!(true));
                }
                if chat.agent != schedule::Agent::Codex {
                    row.metadata.insert("gpuiAgent".into(), json!(chat.agent));
                }
                NullwaveApp::metadata_ids(
                    &mut self.retained.metadata,
                    "archivedThreads",
                    &key,
                    false,
                );
                NullwaveApp::metadata_history(&mut self.retained.metadata, Some(row), false);
                self.history.retain(|r| r.id != key);
                if let Some(rows) = &mut self.retained.history_index {
                    rows.retain(|r| r.id != key)
                }
            }
            Kind::Cli(tool, _) => {
                let tab = slot.terminal_spec.clone().unwrap_or_else(|| store::Tab {
                    id: slot.key(),
                    tool: TOOLS[*tool].0.into(),
                    name: None,
                    metadata: Default::default(),
                });
                NullwaveApp::metadata_terminal(&mut self.retained.metadata, Some(tab), false);
            }
        }
        self.remove_slot(index);
        Ok(())
    }

    pub(super) fn restore_entry(&mut self, row: History) -> Uuid {
        for key in ["archivedThreads", "dismissedThreads"] {
            NullwaveApp::metadata_ids(&mut self.retained.metadata, key, &row.id, true);
        }
        NullwaveApp::metadata_history(&mut self.retained.metadata, Some(row.clone()), true);
        if let Some(rows) = &mut self.retained.history_index {
            rows.retain(|h| h.id != row.id);
        }
        let mut chat = Chat::resume(&row);
        chat.agent = row
            .metadata
            .get("gpuiAgent")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if row.metadata.get("gpuiEmptyComposer") == Some(&Value::Bool(true)) {
            chat.id = None;
        } else {
            if let Some(s) = self
                .slots
                .iter()
                .find(|s| matches!(&s.kind,Kind::Chat(c) if c.agent==chat.agent && c.id==chat.id))
            {
                return s.id;
            }
            if chat.agent == schedule::Agent::Codex && !self.history.iter().any(|h| h.id == row.id)
            {
                self.history.push(row);
            }
        }
        let mut slot = Slot::new(Kind::Chat(chat));
        if let Some(thread) = slot.conversation_id() {
            slot.execution_root = self.assigned_directory(thread);
        }
        let id = slot.id;
        self.slots.push(slot);
        self.sync_slot_order();
        id
    }

    fn place_in_split(&mut self, id: Uuid) -> bool {
        if !self
            .slot(id)
            .is_some_and(|s| matches!(s.kind, Kind::Cli(..)))
        {
            return false;
        }
        if self.selected == Some(id) {
            self.inspector = Default::default();
            self.selected = self.slots.iter().find(|s| s.id != id).map(|s| s.id);
        }
        self.split = Some(id);
        self.split_open = true;
        self.files = false;
        true
    }
    pub(super) fn remove_slot(&mut self, index: usize) {
        let id = self.slots.remove(index).id;
        if self.split == Some(id) {
            self.split = None;
            self.split_open = false;
        }
        if self.selected == Some(id) {
            self.inspector = Default::default();
            self.selected = self.slots[index..]
                .iter()
                .chain(self.slots[..index].iter().rev())
                .find(|s| Some(s.id) != self.split)
                .map(|s| s.id);
        }
    }
    fn dismiss(&mut self, entry: &EntryId) -> Result<()> {
        let index = self.slots.iter().position(|s| match entry {
            EntryId::Live(id) => s.id == *id,
            EntryId::Saved(id) => matches!(&s.kind,Kind::Chat(c) if c.id.as_ref()==Some(id)),
        });
        let thread = if let Some(index) = index {
            let slot = &self.slots[index];
            ensure!(slot.can_remove(), "请先停止任务或处理草稿");
            let id = match &slot.kind {
                Kind::Chat(c) if c.agent == schedule::Agent::Codex => c.id.clone(),
                Kind::Cli(0, _) => slot.conversation_id().map(str::to_owned),
                _ => None,
            };
            self.remove_slot(index);
            id
        } else if let EntryId::Saved(id) = entry {
            ensure!(self.history.iter().any(|r| r.id == *id), "会话已关闭");
            Some(id.clone())
        } else {
            anyhow::bail!("会话已关闭")
        };
        if let Some(thread) = thread
            && !self
                .slots
                .iter()
                .any(|s| s.conversation_id() == Some(&thread))
        {
            NullwaveApp::metadata_ids(
                &mut self.retained.metadata,
                "dismissedThreads",
                &thread,
                false,
            );
            if let Some(i) = self.history.iter().position(|h| h.id == thread) {
                let row = self.history.remove(i);
                let kept = self.retained.history_index.get_or_insert_default();
                kept.retain(|h| h.id != thread);
                kept.push(row);
            }
        }
        Ok(())
    }
}

impl NullwaveApp {
    pub(super) fn session_menu_at(&mut self, target: Target, at: (f32, f32)) {
        if target.locate(&self.projects).is_none() {
            return;
        }
        self.panel_revision.cancel();
        self.session_menu = Menu {
            target: Some(target),
            at,
            ..Default::default()
        };
        self.panel = Some(Panel::SessionMenu);
        self.focus(Field::None);
    }
    pub(super) fn rename_session(&mut self) {
        let Some((project, id)) = self.active_owner() else {
            return;
        };
        self.begin_rename(Target {
            project,
            entry: EntryId::Live(id),
        });
    }
    fn begin_rename(&mut self, target: Target) {
        let Some(i) = target.locate(&self.projects) else {
            return;
        };
        let name = target.title(&self.projects[i]).unwrap().to_owned();
        self.panel_revision.cancel();
        self.session_menu = Menu {
            target: Some(target),
            name,
            ..Default::default()
        };
        self.panel = Some(Panel::Rename);
        self.focus(Field::SessionTitle);
        self.selection = 0..self.session_menu.name.len();
    }
    pub(super) fn save_session_name(&mut self, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::Rename) || self.session_menu.saving {
            return;
        }
        let Some(target) = self.session_menu.target.clone() else {
            return;
        };
        let Some(i) = target.locate(&self.projects) else {
            self.session_menu.problem = "会话已关闭".into();
            return;
        };
        let name = self.session_menu.name.trim().to_owned();
        if self.session_menu.naming != Naming::Session {
            let group = match self.session_menu.naming {
                Naming::RenameGroup(id) => Some(id),
                _ => None,
            };
            match self.projects[i].name_group(&target.entry, group, &name) {
                Ok(()) => {
                    self.panel = None;
                    self.focus(Field::None);
                }
                Err(error) => self.session_menu.problem = error.to_string(),
            }
            cx.notify();
            return;
        }
        if name.is_empty() || name.len() > 1024 || name.chars().any(char::is_control) {
            self.session_menu.problem = "请输入单行会话名称，最长 1024 字节".into();
            return;
        }
        let Some(thread) = target.native_id(&self.projects[i]) else {
            if self.projects[i].instance == target.project
                && target.apply_title(&mut self.projects[i], None, &name)
            {
                self.panel = None;
                self.focus(Field::None);
            }
            return;
        };
        let Some(exe) = self.tools[0].clone() else {
            self.session_menu.problem = "未找到 Codex CLI".into();
            return;
        };
        let project = &self.projects[i];
        let root = target
            .slot(project)
            .and_then(|s| s.execution_root.clone())
            .or_else(|| project.assigned_directory(&thread))
            .unwrap_or_else(|| project.root.clone());
        self.session_menu.problem.clear();
        self.session_menu.saving = true;
        let ticket = self.panel_revision.next();
        let cancel = ticket.clone();
        let task = cx.background_spawn(async move {
            let result = chat::rename_thread(root, exe, &thread, &name, &cancel);
            (result, thread, name)
        });
        cx.spawn(async move |app, cx| {
            let (result, thread, name) = task.await;
            let _ = app.update(cx, |app, cx| {
                if app.panel != Some(Panel::Rename)
                    || !app.panel_revision.accepts(&ticket)
                    || app.session_menu.target.as_ref() != Some(&target)
                {
                    return;
                }
                app.session_menu.saving = false;
                if let Err(e) = result {
                    app.session_menu.problem = e.to_string()
                } else if let Some(i) = target.locate(&app.projects)
                    && target.apply_title(&mut app.projects[i], Some(&thread), &name)
                {
                    app.panel = None;
                    app.focus(Field::None);
                } else {
                    app.session_menu.problem = "目标会话已变更".into();
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn close_session(&mut self, i: usize, entry: EntryId, cx: &mut Context<Self>) {
        let p = &mut self.projects[i];
        let before = (p.selected, p.split);
        if let Err(e) = p.dismiss(&entry) {
            self.notice = e.to_string();
            return;
        }
        if self.current == Some(i) && before != (p.selected, p.split) {
            if !p.files
                && let Some(id) = p.selected
            {
                self.activate(id, cx);
            } else {
                self.focus(Field::None);
            }
        }
    }
    pub(super) fn session_choice(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if self.panel != Some(Panel::SessionMenu) {
            return;
        }
        if choice == Choice::Reviews {
            self.session_menu.reviews = true;
            return;
        }
        self.panel = None;
        let Some(target) = self.session_menu.target.take() else {
            return;
        };
        let Some(i) = target.locate(&self.projects) else {
            return;
        };
        let p = &self.projects[i];
        let slot = target.slot(p);
        let live = slot.map(|s| s.id);
        let saved = match &target.entry {
            EntryId::Saved(id) => p.history.iter().position(|r| r.id == *id),
            _ => None,
        };
        match choice {
            Choice::NewGroup | Choice::RenameGroup => {
                let (naming, name) = if choice == Choice::RenameGroup {
                    let Some(group) = p
                        .group_for(&target.entry)
                        .and_then(|id| p.retained.gpui_session_groups.iter().find(|g| g.id == id))
                    else {
                        return;
                    };
                    (Naming::RenameGroup(group.id), group.name.clone())
                } else {
                    (Naming::NewGroup, String::new())
                };
                self.session_menu = Menu {
                    target: Some(target),
                    naming,
                    name,
                    ..Default::default()
                };
                self.panel = Some(Panel::Rename);
                self.focus(Field::SessionTitle);
                self.selection = 0..self.session_menu.name.len();
            }
            Choice::Ungroup => self.projects[i].ungroup(&target.entry),
            Choice::Rename => self.begin_rename(target),
            Choice::CopyId => {
                let id = match target.entry {
                    EntryId::Live(id) => slot
                        .and_then(Slot::conversation_id)
                        .map(str::to_owned)
                        .unwrap_or_else(|| id.to_string()),
                    EntryId::Saved(id) => id,
                };
                cx.write_to_clipboard(ClipboardItem::new_string(id));
                self.notice = "已复制会话 ID".into();
            }
            Choice::Close => self.close_session(i, target.entry, cx),
            Choice::Archive => {
                self.select(i, cx);
                if let Some(id) = live {
                    self.archive_slot(id, cx);
                } else if let Some(j) = saved {
                    self.archive_history(i, j, cx)
                }
            }
            Choice::Prompts | Choice::Handoff => {
                if let Some(id) = live {
                    self.select(i, cx);
                    if self.projects[i].split == Some(id) {
                        self.projects[i].split = None;
                        self.projects[i].split_open = false;
                    }
                    self.activate(id, cx);
                } else if let Some(j) = saved {
                    self.resume(i, j, cx)
                }
                self.toggle(
                    if choice == Choice::Prompts {
                        Panel::Prompts
                    } else {
                        Panel::Handoff
                    },
                    cx,
                );
            }
            Choice::Split => {
                let Some(id) = live else { return };
                if let Err(e) = self.prepare_terminal(i, id, cx) {
                    self.notice = e.to_string();
                    return;
                }
                self.select(i, cx);
                if self.projects[i].place_in_split(id) {
                    if let Some(primary) = self.projects[i].selected {
                        self.activate(primary, cx);
                    }
                    self.focus(Field::Terminal(id));
                }
            }
            Choice::Review(tool, cli) => {
                if !self.handoff_tools().contains(&tool) || self.tools[tool].is_none() {
                    self.notice = "请选择已安装的 Agent".into();
                    return;
                }
                self.select(i, cx);
                if tool == 0 && !cli {
                    self.act(Action::NewChat, cx);
                    self.chat_request(Some(Request::Review), cx);
                } else {
                    let mut slot = Slot::new(Kind::Cli(tool, None));
                    slot.set_name(format!("{} 审查", TOOLS[tool].1));
                    slot.pending_args = Some(if tool == 0 {
                        vec!["review".into(), "--uncommitted".into()]
                    } else {
                        vec!["请审查当前项目尚未提交的修改，包括暂存、未暂存和新增的文件。请报告具体问题、文件位置及影响。".into()]
                    });
                    let id = slot.id;
                    self.projects[i].slots.push(slot);
                    self.activate(id, cx);
                }
            }
            Choice::Reviews => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_archive_round_trip_keeps_name_and_never_resumes_a_local_id() {
        let mut p = Project::new("/tmp".into());
        let slot = Slot::new(Kind::Chat(Chat {
            title: "尚无消息".into(),
            ..Default::default()
        }));
        let id = slot.id;
        p.selected = Some(id);
        p.slots.push(slot);
        p.archive_entry(id).unwrap();
        let mut p = Project::restore(p.snapshot());
        let row = archive_threads(&p.retained).pop().unwrap().row;
        let next = p.restore_entry(row);
        assert_eq!(p.slot(next).unwrap().label(), "尚无消息");
        assert!(p.slot(next).unwrap().conversation_id().is_none());
        assert!(archive_threads(&p.retained).is_empty());
        assert!(p.history.is_empty());
        let mut p = example();
        p.chat_mut().unwrap().title = "新会话 1".into();
        p.history[0].title = "新会话 1".into();
        p.archive_entry(p.selected.unwrap()).unwrap();
        let row = archive_threads(&p.retained).pop().unwrap().row;
        let next = p.restore_entry(row);
        assert_eq!(p.slot(next).unwrap().conversation_id(), Some("thread"));
    }
    fn example() -> Project {
        let mut p = Project::new("/tmp".into());
        p.history.push(History {
            id: "thread".into(),
            title: "原名".into(),
            ..Default::default()
        });
        let s = Slot::new(Kind::Chat(Chat::resume(&p.history[0])));
        p.selected = Some(s.id);
        p.slots.push(s);
        p
    }
    #[test]
    fn target_survives_reordering_but_rejects_replaced_threads() {
        let mut p = example();
        let key = Target {
            project: p.instance,
            entry: EntryId::Live(p.selected.unwrap()),
        };
        p.history.insert(
            0,
            History {
                id: "other".into(),
                ..Default::default()
            },
        );
        assert!(key.apply_title(&mut p, Some("thread"), "修改"));
        assert_eq!(p.active().unwrap().label(), "修改");
        assert_eq!(p.history[1].title, "修改");
        assert_eq!(p.history[0].title, "");
        p.chat_mut().unwrap().id = Some("replacement".into());
        assert!(!key.apply_title(&mut p, Some("thread"), "旧请求"));
        assert!(!key.apply_title(&mut example(), Some("thread"), "错误项目"));
    }
    #[test]
    fn dismiss_preserves_drafts_and_chooses_a_neighbor() {
        let mut p = example();
        let next = Slot::new(Kind::Chat(Chat::default()));
        let next_id = next.id;
        p.slots.push(next);
        let target = EntryId::Live(p.selected.unwrap());
        p.chat_mut().unwrap().draft = "保留".into();
        assert!(p.dismiss(&target).is_err());
        assert_eq!(p.chat().unwrap().draft, "保留");
        p.chat_mut().unwrap().draft.clear();
        p.dismiss(&target).unwrap();
        assert_eq!(p.selected, Some(next_id));
        let restored = Project::restore(p.snapshot());
        assert_eq!(restored.slots.len(), 1);
        assert!(restored.history.is_empty());
        assert!(restore::hidden_threads(&restored.retained.metadata).contains("thread"));
    }
    #[test]
    fn any_cli_can_be_moved_without_losing_the_primary_draft() {
        let mut p = example();
        let original = p.selected;
        p.chat_mut().unwrap().draft = "不丢".into();
        let mut term = Slot::new(Kind::Cli(3, None));
        term.set_name("副终端".into());
        let id = term.id;
        p.slots.push(term);
        assert!(!p.place_in_split(original.unwrap()));
        p.selected = Some(id);
        assert!(p.place_in_split(id));
        assert_eq!(p.selected, original);
        let mut restored = Project::restore(p.snapshot());
        assert_eq!(restored.split, Some(id));
        assert!(restored.split_open);
        assert_eq!(restored.slot(id).unwrap().label(), "副终端");
        assert_eq!(restored.chat().unwrap().draft, "不丢");
        restored.dismiss(&EntryId::Live(id)).unwrap();
        assert_eq!(restored.split, None);
        assert!(!restored.split_open);
        assert_eq!(restored.selected, original);
    }
}

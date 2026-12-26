//! Swift's sidebarOrder interleaves active tabs and saved threads. Resolve drag
//! targets against current IDs because history can change during the gesture.
use super::*;
use session_actions::{EntryId, Target};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Row {
    Live(usize),
    Saved(usize),
}

pub(super) enum Block {
    Session(Row),
    Group(usize, Vec<Row>),
}

impl Project {
    pub(super) fn slot_matches_key(slot: &Slot, key: &str) -> bool {
        slot.id.to_string().eq_ignore_ascii_case(key)
            || slot
                .conversation_id()
                .is_some_and(|id| id.eq_ignore_ascii_case(key))
    }

    // Keep placeholders for late history and unsupported tabs in the saved
    // sequence. Only materialized entries participate in display/navigation.
    fn visit_sidebar(&self, mut visit: impl FnMut(Option<Row>, &str)) {
        self.visit_sidebar_excluding(&HashSet::new(), &mut visit);
    }

    fn visit_sidebar_excluding(
        &self,
        hidden_threads: &HashSet<String>,
        mut visit: impl FnMut(Option<Row>, &str),
    ) {
        let is_hidden_thread = |id: &str| hidden_threads.contains(&id.to_ascii_lowercase());
        let retained = self.retained.sidebar_order.as_deref().unwrap_or_default();
        let mut keys = HashMap::with_capacity(self.slots.len() * 2 + self.history.len());
        let mut rows = Vec::with_capacity(self.slots.len() + self.history.len());
        let mut aliases = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.collaboration_run.is_some()
                || is_hidden_thread(&slot.key())
                || matches!(&slot.kind, Kind::Chat(chat) if chat.title.starts_with("定时 · "))
            {
                continue;
            }
            let local = slot.id.to_string();
            let index = rows.len();
            keys.insert(local.clone(), index);
            rows.push((Row::Live(i), slot.key()));
            if let Some(thread) = slot.conversation_id() {
                aliases.push((local, thread.to_ascii_lowercase(), index));
            }
        }
        for i in self.saved_indices() {
            if is_hidden_thread(&self.history[i].id) || self.history[i].title.starts_with("定时 · ")
            {
                continue;
            }
            keys.entry(self.history[i].id.to_ascii_lowercase())
                .or_insert(rows.len());
            rows.push((Row::Saved(i), self.history[i].id.clone()));
        }
        // Swift replaces a temporary tab UUID in place on thread/start.
        // A terminal's own UUID also takes priority over its history alias.
        let mut reserved = vec![false; rows.len()];
        for key in retained {
            if let Some(&index) = keys.get(&key.to_ascii_lowercase()) {
                reserved[index] = true;
            }
        }
        for (local, thread, index) in aliases {
            if thread != local {
                keys.entry(thread)
                    .or_insert(if reserved[index] { usize::MAX } else { index });
            }
        }
        let mut emitted = vec![false; rows.len()];
        let mut missing = HashSet::new();
        for old in retained {
            let folded = old.to_ascii_lowercase();
            if is_hidden_thread(old) {
                continue;
            }
            match keys.get(&folded).copied() {
                Some(usize::MAX) => continue,
                Some(index) if !emitted[index] => {
                    emitted[index] = true;
                    let (row, key) = &rows[index];
                    visit(
                        Some(*row),
                        if key.eq_ignore_ascii_case(old) {
                            old
                        } else {
                            key
                        },
                    );
                }
                None if !old.is_empty() && missing.insert(folded) => visit(None, old),
                _ => {}
            }
        }
        for ((row, key), used) in rows.into_iter().zip(emitted) {
            if !used {
                visit(Some(row), &key);
            }
        }
    }

    pub(super) fn sidebar_rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.history.len() + self.slots.len());
        self.visit_sidebar(|row, _| rows.extend(row));
        rows
    }

    // Emit a group at the position of its first visible member. Keep the
    // underlying order intact, including placeholders for late history.
    pub(super) fn sidebar_blocks(&self) -> Vec<Block> {
        self.sidebar_blocks_filtered(&HashSet::new())
    }

    pub(super) fn sidebar_blocks_excluding(&self, hidden_threads: &HashSet<String>) -> Vec<Block> {
        self.sidebar_blocks_filtered(hidden_threads)
    }

    fn sidebar_blocks_filtered(&self, hidden_threads: &HashSet<String>) -> Vec<Block> {
        let groups = &self.retained.gpui_session_groups;
        let mut by_key = HashMap::new();
        for (i, group) in groups.iter().enumerate() {
            for key in &group.members {
                by_key.entry(key.to_ascii_lowercase()).or_insert(i);
            }
        }
        let mut positions = vec![None; groups.len()];
        let mut blocks = Vec::new();
        self.visit_sidebar_excluding(hidden_threads, |row, key| {
            let Some(row) = row else { return };
            let group = (!by_key.is_empty())
                .then(|| {
                    by_key
                        .get(&key.to_ascii_lowercase())
                        .copied()
                        .or_else(|| match row {
                            Row::Live(i) => by_key.get(&self.slots[i].id.to_string()).copied(),
                            Row::Saved(_) => None,
                        })
                })
                .flatten();
            if let Some(i) = group {
                let pos = *positions[i].get_or_insert_with(|| {
                    blocks.push(Block::Group(i, Vec::new()));
                    blocks.len() - 1
                });
                if let Block::Group(_, rows) = &mut blocks[pos] {
                    rows.push(row);
                }
            } else {
                blocks.push(Block::Session(row));
            }
        });
        blocks
    }

    pub(super) fn adjacent_session(&self, delta: isize) -> Option<Uuid> {
        let ids: Vec<_> = self
            .sidebar_blocks()
            .into_iter()
            .flat_map(|block| match block {
                Block::Session(row) => vec![row],
                Block::Group(i, rows) if !self.retained.gpui_session_groups[i].collapsed => rows,
                Block::Group(..) => Vec::new(),
            })
            .filter_map(|row| match row {
                Row::Live(i) if Some(self.slots[i].id) != self.split => Some(self.slots[i].id),
                _ => None,
            })
            .collect();
        if ids.is_empty() {
            return None;
        }
        let start = ids
            .iter()
            .position(|&id| Some(id) == self.selected)
            .map_or(if delta > 0 { -1 } else { 0 }, |i| i as isize);
        Some(ids[(start + delta).rem_euclid(ids.len() as isize) as usize])
    }

    fn sidebar_key(&self, row: Row) -> String {
        match row {
            Row::Live(i) => self.slots[i].key(),
            Row::Saved(i) => self.history[i].id.clone(),
        }
    }

    fn resolve_row(&self, entry: &EntryId) -> Option<Row> {
        match entry {
            EntryId::Live(id) => self.slots.iter().position(|s| s.id == *id).map(Row::Live),
            EntryId::Saved(id) => self
                .saved_indices()
                .find(|&i| self.history[i].id == *id)
                .map(Row::Saved),
        }
    }

    pub(super) fn group_for(&self, entry: &EntryId) -> Option<Uuid> {
        let row = self.resolve_row(entry)?;
        let key = self.sidebar_key(row);
        let local = match row {
            Row::Live(i) => Some(self.slots[i].id.to_string()),
            Row::Saved(_) => None,
        };
        self.retained
            .gpui_session_groups
            .iter()
            .find(|group| {
                group.members.iter().any(|id| {
                    id.eq_ignore_ascii_case(&key)
                        || local.as_ref().is_some_and(|v| id.eq_ignore_ascii_case(v))
                })
            })
            .map(|g| g.id)
    }

    // Before persisting or moving an entry, replace a provisional tab UUID
    // with its server thread ID. Missing history may still arrive later.
    pub(super) fn normalized_groups(&self) -> Vec<store::SessionGroup> {
        let mut groups = self.retained.gpui_session_groups.clone();
        if groups.is_empty() {
            return groups;
        }
        let aliases: HashMap<_, _> = self
            .slots
            .iter()
            .filter_map(|slot| match &slot.kind {
                Kind::Chat(chat) => Some((slot.id.to_string(), chat.id.as_deref()?)),
                _ => None,
            })
            .collect();
        let mut seen = HashSet::new();
        for group in &mut groups {
            group.members.retain_mut(|key| {
                if let Some(thread) = aliases.get(&key.to_ascii_lowercase()) {
                    *key = thread.to_string();
                }
                !key.is_empty() && seen.insert(key.to_ascii_lowercase())
            });
        }
        groups.retain(|g| !g.members.is_empty());
        groups
    }

    fn assign_group(&mut self, key: &str, destination: Option<Uuid>) {
        if self.retained.gpui_session_groups.is_empty() {
            return;
        }
        let mut groups = self.normalized_groups();
        for g in &mut groups {
            g.members.retain(|id| !id.eq_ignore_ascii_case(key));
            if Some(g.id) == destination {
                g.members.push(key.to_owned());
                g.collapsed = false;
            }
        }
        groups.retain(|g| !g.members.is_empty());
        self.retained.gpui_session_groups = groups;
    }

    pub(super) fn ungroup(&mut self, entry: &EntryId) {
        if let Some(row) = self.resolve_row(entry) {
            self.assign_group(&self.sidebar_key(row), None);
        }
    }

    pub(super) fn name_group(
        &mut self,
        entry: &EntryId,
        group: Option<Uuid>,
        name: &str,
    ) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control),
            "请输入 1 到 64 个字符的单行组名"
        );
        let row = self
            .resolve_row(entry)
            .ok_or_else(|| anyhow::anyhow!("会话已变更"))?;
        if let Some(id) = group {
            let g = self
                .retained
                .gpui_session_groups
                .iter_mut()
                .find(|g| g.id == id)
                .ok_or_else(|| anyhow::anyhow!("分组已变更"))?;
            g.name = name.to_owned();
        } else {
            let key = self.sidebar_key(row);
            self.assign_group(&key, None);
            self.retained.gpui_session_groups.push(store::SessionGroup {
                id: Uuid::new_v4(),
                name: name.to_owned(),
                members: vec![key],
                collapsed: false,
            });
        }
        Ok(())
    }

    pub(super) fn sidebar_order(&self) -> Vec<String> {
        let mut order = Vec::with_capacity(self.history.len() + self.slots.len());
        self.visit_sidebar(|_, key| order.push(key.to_owned()));
        order
    }

    pub(super) fn sync_slot_order(&mut self) {
        let mut ranks = HashMap::new();
        for row in self.sidebar_rows() {
            if let Row::Live(i) = row {
                ranks.insert(self.slots[i].id, ranks.len());
            }
        }
        self.slots
            .sort_by_key(|slot| ranks.get(&slot.id).copied().unwrap_or(usize::MAX));
    }

    pub(super) fn forget_assignment(&mut self, id: &str) {
        if let Some(list) = self
            .retained
            .metadata
            .get_mut("assignedThreads")
            .and_then(Value::as_array_mut)
        {
            list.retain(|r| r["id"] != id);
        }
    }
}

pub(super) fn move_entry(
    projects: &mut [Project],
    source: &Target,
    destination: Uuid,
    relative: Option<&EntryId>,
    before: bool,
) -> Result<()> {
    let missing = || anyhow::anyhow!("会话列表已变更，请重新拖动");
    let from = source.locate(projects).ok_or_else(missing)?;
    let to = projects
        .iter()
        .position(|p| p.instance == destination)
        .ok_or_else(missing)?;
    let row = projects[from]
        .resolve_row(&source.entry)
        .ok_or_else(missing)?;
    let key = projects[from].sidebar_key(row);
    let target = if let Some(id) = relative {
        let anchor = projects[to].resolve_row(id).ok_or_else(missing)?;
        if from == to && anchor == row {
            return Ok(());
        }
        Some(projects[to].sidebar_key(anchor))
    } else {
        None
    };
    let group = relative.and_then(|entry| projects[to].group_for(entry));
    let mut order = projects[to].sidebar_order();
    order.retain(|k| !k.eq_ignore_ascii_case(&key));
    let pos = if let Some(target) = target {
        order
            .iter()
            .position(|k| k.eq_ignore_ascii_case(&target))
            .ok_or_else(missing)?
            + usize::from(!before)
    } else {
        order.len()
    };
    if from != to {
        let Row::Saved(i) = row else {
            anyhow::bail!("正在运行的会话暂不能移动到其他项目")
        };
        let dest = &projects[to];
        ensure!(
            !dest
                .slots
                .iter()
                .any(|s| s.key() == key || s.conversation_id() == Some(key.as_str()))
                && !dest.history.iter().any(|r| r.id == key),
            "目标项目中已有此会话"
        );
        ensure!(
            !dest
                .retained
                .metadata
                .get("collaborationThreadIDs")
                .and_then(Value::as_array)
                .is_some_and(|ids| ids.iter().any(|id| id == &key)),
            "协作会话不可移动"
        );
        let mut thread = projects[from].history[i].clone();
        if thread
            .metadata
            .get("cwd")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            thread
                .metadata
                .insert("cwd".into(), json!(projects[from].root));
        }
        let entry = serde_json::to_value(&thread)?;
        ensure!(
            dest.retained
                .metadata
                .get("assignedThreads")
                .is_none_or(|v| v.is_null() || v.is_array()),
            "目标项目的会话记录无效"
        );
        let src = &mut projects[from];
        src.assign_group(&key, None);
        src.history.remove(i);
        src.forget_assignment(&key);
        NullwaveApp::metadata_ids(&mut src.retained.metadata, "movedThreadIDs", &key, false);
        if let Some(old) = &mut src.retained.sidebar_order {
            old.retain(|k| k != &key);
        }
        let dest = &mut projects[to];
        for name in ["movedThreadIDs", "dismissedThreads", "archivedThreads"] {
            NullwaveApp::metadata_ids(&mut dest.retained.metadata, name, &key, true);
        }
        NullwaveApp::metadata_history(&mut dest.retained.metadata, Some(thread.clone()), true);
        if let Some(rows) = &mut dest.retained.history_index {
            rows.retain(|h| h.id != key);
        }
        dest.forget_assignment(&key);
        let list = dest
            .retained
            .metadata
            .entry("assignedThreads")
            .or_insert_with(|| json!([]));
        if list.is_null() {
            *list = json!([]);
        }
        list.as_array_mut().unwrap().push(entry);
        dest.history.push(thread);
    }
    projects[to].assign_group(&key, group);
    order.insert(pos, key);
    projects[to].retained.sidebar_order = Some(order);
    projects[to].sync_slot_order();
    Ok(())
}

pub(super) fn drop_into_group(
    projects: &mut [Project],
    source: &Target,
    destination: Uuid,
    group: Uuid,
) -> Result<()> {
    let p = projects
        .iter()
        .find(|p| p.instance == destination)
        .ok_or_else(|| anyhow::anyhow!("项目已关闭"))?;
    let anchor = p
        .sidebar_blocks()
        .into_iter()
        .find_map(|block| match block {
            Block::Group(i, rows) if p.retained.gpui_session_groups[i].id == group => {
                rows.last().copied()
            }
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("分组已变更，请重新拖动"))?;
    let entry = match anchor {
        Row::Live(i) => EntryId::Live(p.slots[i].id),
        Row::Saved(i) => EntryId::Saved(p.history[i].id.clone()),
    };
    move_entry(projects, source, destination, Some(&entry), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_and_collaboration_sessions_are_omitted_from_project_sidebar() {
        let mut project = Project::new(PathBuf::from("/project"));
        let visible = Slot::new(Kind::Chat(Chat {
            id: Some("visible-thread".into()),
            title: "普通会话".into(),
            ..Default::default()
        }));
        let scheduled = Slot::new(Kind::Chat(Chat {
            id: Some("scheduled-thread".into()),
            title: "自动任务".into(),
            ..Default::default()
        }));
        let titled_schedule = Slot::new(Kind::Chat(Chat {
            id: Some("titled-schedule".into()),
            title: "定时 · 每日整理".into(),
            ..Default::default()
        }));
        let mut collaboration = Slot::new(Kind::Chat(Chat {
            id: Some("room-thread".into()),
            title: "协作 Agent".into(),
            ..Default::default()
        }));
        collaboration.collaboration_run = Some(CollaborationRunLink {
            run_id: "run".into(),
            task_id: "task".into(),
            agent_id: "agent".into(),
            workspace_mode: "shared_write".into(),
            file_write_mode: "approval".into(),
            finished: false,
        });
        project
            .slots
            .extend([visible, scheduled, titled_schedule, collaboration]);
        project.history = vec![
            History {
                id: "saved-schedule".into(),
                title: "定时任务历史".into(),
                ..Default::default()
            },
            History {
                id: "saved-visible".into(),
                title: "可见历史".into(),
                ..Default::default()
            },
        ];
        let hidden = HashSet::from(["scheduled-thread".to_owned(), "saved-schedule".to_owned()]);
        let visible = project
            .sidebar_blocks_excluding(&hidden)
            .into_iter()
            .flat_map(|block| match block {
                Block::Session(row) => vec![row],
                Block::Group(_, rows) => rows,
            })
            .map(|row| project.sidebar_key(row))
            .collect::<Vec<_>>();
        assert_eq!(visible, ["visible-thread", "saved-visible"]);
    }

    #[test]
    fn group_survives_thread_start_resume_move_and_rename() -> Result<()> {
        let local = Uuid::new_v4();
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/a","historyIndex":[{"id":"past","title":"旧"}],
            "gpuiChats":[{"id":local,"thread":null,"draft":"未发送","title":"新会话"}],
            "gpuiSelectedChat":local
        }))?);
        let owner = p.instance;
        let entry = EntryId::Live(local);
        assert!(p.name_group(&entry, None, "  ").is_err());
        p.name_group(&entry, None, " 调试 ")?;
        let group = p.group_for(&entry).unwrap();
        p.chat_mut()
            .unwrap()
            .handle(chat::Event::Ready("server".into()));
        assert_eq!(p.group_for(&entry), Some(group));
        let saved = Target {
            project: owner,
            entry: EntryId::Saved("past".into()),
        };
        assert!(
            drop_into_group(std::slice::from_mut(&mut p), &saved, owner, Uuid::new_v4()).is_err()
        );
        assert!(p.group_for(&saved.entry).is_none());
        drop_into_group(std::slice::from_mut(&mut p), &saved, owner, group)?;
        p.name_group(&entry, Some(group), "排查")?;
        let mut p = Project::restore(serde_json::from_value(serde_json::to_value(p.snapshot())?)?);
        assert_eq!(p.retained.gpui_session_groups[0].name, "排查");
        assert_eq!(
            p.retained.gpui_session_groups[0].members,
            ["server", "past"]
        );
        let past = p.history.iter().position(|r| r.id == "past").unwrap();
        let resumed = EntryId::Live(p.resume_history(past).unwrap());
        assert_eq!(p.group_for(&resumed), Some(group));
        p.ungroup(&resumed);
        assert!(p.group_for(&resumed).is_none());
        p.ungroup(&entry);
        assert!(p.retained.gpui_session_groups.is_empty());
        assert_eq!(p.sidebar_rows().len(), 2);
        Ok(())
    }

    #[test]
    fn navigation_follows_group_order_and_respects_collapse_after_restore() -> Result<()> {
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/project","threads":["a","b","c","d"], "selectedThread":"a",
            "sidebarOrder":["a","b","c","d"],
            "gpuiSessionGroups":[{"id":Uuid::new_v4(),"name":"调试","members":["a","c"]}]
        }))?);
        let next = |p: &Project| p.slot(p.adjacent_session(1).unwrap()).unwrap().key();
        assert_eq!(next(&p), "c");
        p.selected = p.slots.iter().find(|s| s.key() == "d").map(|s| s.id);
        let mut saved = serde_json::to_value(p.snapshot())?;
        saved["gpuiSessionGroups"][0]["collapsed"] = json!(true);
        let p = Project::restore(serde_json::from_value(saved)?);
        assert_eq!(next(&p), "b");
        assert_eq!(p.sidebar_order(), ["a", "b", "c", "d"]);
        Ok(())
    }

    #[test]
    fn delayed_history_keeps_its_reserved_position_and_supplies_live_metadata() -> Result<()> {
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/a", "threads":["live"], "selectedThread":"live",
            "historyIndex":[{"id":"last","title":"末条"}],
            "sidebarOrder":["late","live","last","late"]
        }))?);
        p.chat_mut().unwrap().draft = "保留".into();
        let mut p = Project::restore(p.snapshot());
        let rows = ["last", "new", "live", "late"].map(|id| History {
            id: id.into(),
            title: format!("记录 {id}"),
            metadata: [("cwd".into(), json!("/a")), ("model".into(), json!("test"))]
                .into_iter()
                .collect(),
        });
        assert!(p.merge_history(rows.to_vec()));
        assert_eq!(p.active().unwrap().label(), "记录 live");
        assert_eq!(p.sidebar_order(), ["late", "live", "last", "new"]);
        assert_eq!(
            p.history.iter().find(|r| r.id == "live").unwrap().metadata["model"],
            "test"
        );
        assert_eq!(p.chat_mut().unwrap().draft, "保留");
        assert!(!p.merge_history(rows.to_vec()));
        let late = p.history.iter().position(|r| r.id == "late").unwrap();
        p.resume_history(late).unwrap();
        let p = Project::restore(p.snapshot());
        assert_eq!(p.sidebar_order(), ["late", "live", "last", "new"]);
        assert_eq!(p.slots[0].key(), "late");
        Ok(())
    }

    #[test]
    fn server_id_replaces_the_local_slot_in_place_and_remains_draggable() -> Result<()> {
        let local = Uuid::new_v4();
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/a","historyIndex":[{"id":"past","title":"旧"},{"id":"other","title":"另一个"}],
            "sidebarOrder":["past",local.to_string().to_uppercase(),"other"],
            "gpuiChats":[{"id":local,"thread":null,"draft":"草稿","title":"新会话"}],
            "gpuiSelectedChat":local
        }))?);
        p.chat_mut()
            .unwrap()
            .handle(chat::Event::Ready("server".into()));
        assert_eq!(p.sidebar_order(), ["past", "server", "other"]);
        let owner = p.instance;
        move_entry(
            std::slice::from_mut(&mut p),
            &Target {
                project: owner,
                entry: EntryId::Saved("other".into()),
            },
            owner,
            Some(&EntryId::Live(local)),
            true,
        )?;
        let p = Project::restore(p.snapshot());
        assert_eq!(p.sidebar_order(), ["past", "other", "server"]);
        assert_eq!(p.selected, Some(local));
        Ok(())
    }

    #[test]
    fn terminal_order_uses_the_tab_position_even_if_history_lists_its_thread_first() -> Result<()> {
        let id = Uuid::new_v4();
        let terminal = id.to_string().to_uppercase();
        let p = Project::restore(serde_json::from_value(json!({
            "path":"/a","threads":["live","cli"],"selectedThread":"cli",
            "terminals":[{"id":terminal,"tool":"codex","codexSessionID":"cli"}],
            "sidebarOrder":["cli","live",terminal,"old"],
            "historyIndex":[{"id":"cli","title":"终端"},{"id":"old","title":"旧"}]
        }))?);
        assert_eq!(p.sidebar_order(), ["live", &terminal, "old"]);
        assert_eq!(p.selected, Some(id));
        assert_eq!(p.slots[0].key(), "live");
        assert_eq!(
            p.sidebar_rows(),
            [Row::Live(0), Row::Live(1), Row::Saved(1)]
        );
        Ok(())
    }

    #[test]
    fn navigation_uses_display_order_and_skips_unopened_threads() -> Result<()> {
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/a", "threads":["a","b","c"], "selectedThread":"a",
            "historyIndex":[{"id":"old","title":"历史"}],
            "sidebarOrder":["a","old","c","b"]
        }))?);
        p.slots.reverse();
        let key = |p: &Project, delta| p.slot(p.adjacent_session(delta).unwrap()).unwrap().key();
        assert_eq!(key(&p, 1), "c");
        assert_eq!(key(&p, -1), "b");
        p.resume_history(0).unwrap();
        assert_eq!(key(&p, 1), "old");
        p.selected = None;
        assert_eq!(key(&p, -1), "b");
        assert_eq!(key(&p, 1), "a");
        Ok(())
    }
    #[test]
    fn discoveries_and_resumes_do_not_shuffle_legacy_history() -> Result<()> {
        let terminal = Uuid::new_v4().to_string().to_uppercase();
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/project", "threads":["live","cli-thread"],
            "tabOrder":["past",terminal,"live"],"sidebarOrder":[],
            "terminals":[{"id":terminal,"tool":"codex","codexSessionID":"cli-thread"}],
            "historyIndex":[{"id":"past","title":"past"},{"id":"cli-thread","title":"cli-thread"},{"id":"other","title":"other"}],
            "assignedThreads":[{"id":"assigned-b","title":"assigned-b"},{"id":"assigned-a","title":"assigned-a"}]
        }))?);
        p.merge_history(vec![serde_json::from_value(
            json!({"id":"new","title":"new","cwd":"/project"}),
        )?]);
        let expected = [
            "past",
            &terminal,
            "live",
            "other",
            "assigned-b",
            "assigned-a",
            "new",
        ];
        assert_eq!(p.sidebar_order(), expected);
        p.resume_history(2).unwrap();
        assert_eq!(p.sidebar_order(), expected);
        assert_eq!(Project::restore(p.snapshot()).sidebar_order(), expected);
        Ok(())
    }
    #[test]
    fn reordering_mixed_rows_preserves_drafts_and_split() -> Result<()> {
        let mut p = Project::restore(serde_json::from_value(json!({"path":"/a",
            "threads":["live"],"selectedThread":"live","historyIndex":[{"id":"old","title":"文档"}],
            "sidebarOrder":["old","live"]}))?);
        p.chat_mut().unwrap().draft = "别丢失".into();
        let terminal = Slot::new(Kind::Cli(2, None));
        let id = terminal.id;
        p.slots.push(terminal);
        p.split = Some(id);
        p.split_open = true;
        let owner = p.instance;
        let selected = p.selected;
        let mut all = [p];
        move_entry(
            &mut all,
            &Target {
                project: owner,
                entry: EntryId::Live(id),
            },
            owner,
            Some(&EntryId::Saved("old".into())),
            true,
        )?;
        assert_eq!(all[0].slots[0].id, id);
        let mut restored = Project::restore(all[0].snapshot());
        let keys = restored
            .sidebar_rows()
            .into_iter()
            .map(|r| restored.sidebar_key(r))
            .collect::<Vec<_>>();
        assert_eq!(keys, [id.to_string(), "old".to_owned(), "live".to_owned()]);
        assert_eq!(restored.selected, selected);
        assert_eq!(restored.chat_mut().unwrap().draft, "别丢失");
        assert!(restored.split_open && restored.split == Some(id));
        Ok(())
    }
    #[test]
    fn assigned_history_keeps_its_directory_across_open_archive_and_relaunch() -> Result<()> {
        let mut p = Project::restore(serde_json::from_value(json!({
            "path":"/b", "threads":["abc"], "selectedThread":"abc",
            "assignedThreads":[{"id":"abc","cwd":"/a","title":"原项目"}],
            "historyIndex":[{"id":"abc","title":"过期索引"}]
        }))?);
        let original = Some(std::path::Path::new("/a"));
        assert_eq!(p.active().unwrap().execution_root.as_deref(), original);
        assert_eq!(p.history[0].title, "原项目");
        p.chat_mut().unwrap().draft = "草稿".into();
        let mut p = Project::restore(p.snapshot());
        assert_eq!(p.active().unwrap().execution_root.as_deref(), original);
        assert_eq!(p.chat_mut().unwrap().draft, "草稿");
        p.chat_mut().unwrap().draft.clear();
        let row = p.history[0].clone();
        p.archive_entry(p.selected.unwrap())?;
        let mut p = Project::restore(p.snapshot());
        assert!(p.history.is_empty());
        let id = p.restore_entry(row);
        assert_eq!(p.slot(id).unwrap().execution_root.as_deref(), original);
        Ok(())
    }
    #[test]
    fn moving_legacy_history_then_double_clicking_opens_one_original_writer() -> Result<()> {
        let mut projects = [Project::new("/old".into()), Project::new("/new".into())];
        projects[0].history.push(History {
            id: "legacy".into(),
            ..Default::default()
        });
        let source = Target {
            project: projects[0].instance,
            entry: EntryId::Saved("legacy".into()),
        };
        let dest = projects[1].instance;
        move_entry(&mut projects, &source, dest, None, false)?;
        let p = &mut projects[1];
        p.selected = p.resume_history(0);
        assert_eq!(p.resume_history(0), p.selected);
        assert_eq!(p.slots.len(), 1);
        assert_eq!(p.session_root(), std::path::Path::new("/old"));
        assert_eq!(p.root, std::path::Path::new("/new"));
        Ok(())
    }
    #[test]
    fn moving_history_is_reversible_and_stale_drops_do_not_lose_rows() -> Result<()> {
        let mut a = Project::new("/a".into());
        a.history.push(serde_json::from_value(
            json!({"id":"abc","cwd":"/a","title":"测试","future":5}),
        )?);
        let b = Project::new("/b".into());
        let target = Target {
            project: a.instance,
            entry: EntryId::Saved("abc".into()),
        };
        let dest = b.instance;
        let mut all = [a, b];
        assert!(
            move_entry(
                &mut all,
                &target,
                dest,
                Some(&EntryId::Saved("gone".into())),
                true
            )
            .is_err()
        );
        assert_eq!(all[0].history.len(), 1);
        move_entry(&mut all, &target, dest, None, false)?;
        assert!(move_entry(&mut all, &target, dest, None, false).is_err());
        let mut all = all.map(|p| Project::restore(p.snapshot()));
        assert!(all[0].history.is_empty());
        assert_eq!(all[1].history[0].metadata["future"], 5);
        let dest = all[0].instance;
        let source = Target {
            project: all[1].instance,
            entry: target.entry,
        };
        move_entry(&mut all, &source, dest, None, false)?;
        let all = all.map(|p| Project::restore(p.snapshot()));
        assert_eq!(all[0].history.len(), 1);
        assert!(all[1].history.is_empty());
        Ok(())
    }
}

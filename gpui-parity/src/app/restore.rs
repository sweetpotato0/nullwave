//! The GPUI snapshot overlays live tabs on the imported workspace. Keep records
//! the current client cannot display, including unknown tools and history data.
use super::*;
use std::collections::{HashMap, HashSet};
use store::SavedChat;

// A sidebar move changes ownership, not the thread's working directory.
// Only explicit assignments can select a directory outside the project.
fn assigned_root(row: &History, project: &std::path::Path) -> Option<PathBuf> {
    let cwd = row.metadata.get("cwd")?.as_str()?;
    if cwd.is_empty() || std::path::Path::new(cwd) == project {
        return None;
    }
    // The worker checks canonicality and existence before spawning the CLI.
    Some(PathBuf::from(cwd))
}

pub(super) fn hidden_threads(metadata: &store::Metadata) -> HashSet<&str> {
    [
        "collaborationThreadIDs",
        "archivedThreads",
        "dismissedThreads",
        "movedThreadIDs",
    ]
    .iter()
    .filter_map(|k| metadata.get(*k)?.as_array())
    .flatten()
    .filter_map(|v| v.as_str())
    .chain(
        metadata
            .get("archivedTerminals")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|t| t["codexSessionID"].as_str()),
    )
    .collect()
}

impl Project {
    pub(super) fn assigned_directory(&self, id: &str) -> Option<PathBuf> {
        let row = self
            .retained
            .metadata
            .get("assignedThreads")?
            .as_array()?
            .iter()
            .find(|row| row["id"].as_str() == Some(id))?;
        assigned_root(&serde_json::from_value(row.clone()).ok()?, &self.root)
    }

    pub(super) fn session_root(&self) -> &PathBuf {
        self.active()
            .and_then(|slot| slot.execution_root.as_ref())
            .unwrap_or(&self.root)
    }

    pub(super) fn resume_history(&mut self, index: usize) -> Option<Uuid> {
        let history = self.history.get(index)?;
        if let Some(slot) = self.slots.iter().find(
            |slot| matches!(&slot.kind, Kind::Chat(chat) if chat.id.as_ref() == Some(&history.id)),
        ) {
            return Some(slot.id);
        }
        let mut slot = Slot::new(Kind::Chat(Chat::resume(history)));
        slot.execution_root = self.assigned_directory(&history.id);
        let id = slot.id;
        self.slots.push(slot);
        self.sync_slot_order();
        Some(id)
    }

    // A late history lookup must not replace restored titles, hidden rows,
    // open conversations or their drafts. Keep the order of existing entries.
    pub(super) fn merge_history(&mut self, rows: Vec<History>) -> bool {
        // The history worker checks the canonical directory and returns the
        // original project spelling. Do not stat every row on the UI thread.
        let same_root =
            |cwd: Option<&str>| cwd.is_some_and(|dir| std::path::Path::new(dir) == self.root);
        let hidden = hidden_threads(&self.retained.metadata);
        let mut blocked: HashSet<String> = hidden.into_iter().map(str::to_owned).collect();
        for row in self.retained.history_index.iter().flatten() {
            let foreign = row
                .metadata
                .get("cwd")
                .and_then(Value::as_str)
                .is_some_and(|dir| !dir.is_empty() && std::path::Path::new(dir) != self.root);
            if foreign {
                blocked.insert(row.id.clone());
            }
        }
        let mut existing: HashMap<_, _> = self
            .history
            .iter()
            .enumerate()
            .map(|(i, r)| (r.id.clone(), i))
            .collect();
        let live: HashMap<_, _> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((s.conversation_id()?.to_owned(), i)))
            .collect();
        let mut changed = false;
        let mut seen = HashSet::new();
        for row in rows {
            if row.id.is_empty()
                || blocked.contains(&row.id)
                || !same_root(row.metadata.get("cwd").and_then(Value::as_str))
                || !seen.insert(row.id.clone())
            {
                continue;
            }
            let slot = live.get(&row.id).copied();
            if let Some(i) = slot
                && let Kind::Chat(c) = &mut self.slots[i].kind
                && c.title.is_empty()
                && !row.title.is_empty()
            {
                c.title.clone_from(&row.title);
                changed = true;
            }
            if let Some(&i) = existing.get(&row.id) {
                let cached = &mut self.history[i];
                if (cached.title.is_empty() || cached.title == "新会话")
                    && !row.title.is_empty()
                    && cached.title != row.title
                {
                    cached.title = row.title;
                    changed = true;
                }
                for (key, value) in row.metadata {
                    let replace = matches!(
                        key.as_str(),
                        "cwd"
                            | "updatedAt"
                            | "model"
                            | "rolloutPath"
                            | "createdAt"
                            | "forkedFromID"
                    );
                    if !value.is_null()
                        && (replace || cached.metadata.get(&key).is_none_or(Value::is_null))
                        && cached.metadata.get(&key) != Some(&value)
                    {
                        cached.metadata.insert(key, value);
                        changed = true;
                    }
                }
            } else if slot.is_none() || row.metadata.keys().any(|k| k != "cwd") {
                // A live slot shadows its summary. Keep real model, time and
                // rollout metadata for the sidebar and usage dashboard.
                existing.insert(row.id.clone(), self.history.len());
                self.history.push(row);
                changed = true;
            }
        }
        if changed {
            self.retained.sidebar_order = Some(self.sidebar_order());
        }
        changed
    }

    pub(super) fn restore(mut saved: SavedProject) -> Self {
        let mut p = Self::new(saved.path.clone());
        p.draft = std::mem::take(&mut saved.gpui_draft);
        let hidden = hidden_threads(&saved.metadata);
        let archived: HashSet<_> = saved
            .metadata
            .get("archivedTerminals")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|t| Uuid::parse_str(t["id"].as_str()?).ok())
            .collect();
        let mut blocked = HashSet::new();
        let assigned: HashMap<_, _> = saved
            .metadata
            .get("assignedThreads")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| serde_json::from_value::<History>(v.clone()).ok())
            .filter(|r| !r.id.is_empty() && !hidden.contains(r.id.as_str()))
            .map(|r| (r.id.clone(), r))
            .collect();
        let assigned_order = saved
            .metadata
            .get("assignedThreads")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| assigned.get(row["id"].as_str()?).cloned());
        let mut seen = HashSet::new();
        for row in saved
            .history_index
            .take()
            .unwrap_or_default()
            .into_iter()
            .chain(assigned_order)
        {
            if !seen.insert(row.id.clone()) {
                continue;
            }
            let row = assigned.get(&row.id).cloned().unwrap_or(row);
            let foreign = row
                .metadata
                .get("cwd")
                .and_then(|v| v.as_str())
                .is_some_and(|dir| !dir.is_empty() && std::path::Path::new(dir) != p.root);
            if (foreign && !assigned.contains_key(&row.id)) || hidden.contains(row.id.as_str()) {
                blocked.insert(row.id.clone());
                saved.history_index.get_or_insert_default().push(row);
            } else {
                p.history.push(row);
            }
        }
        let allowed = |id: &str| !id.is_empty() && !hidden.contains(id) && !blocked.contains(id);
        for tab in saved.terminals.take().unwrap_or_default() {
            let tool = TOOLS.iter().position(|t| t.0 == tab.tool);
            if let (Some(i), Ok(id)) = (tool, Uuid::parse_str(&tab.id))
                && !archived.contains(&id)
            {
                if p.slot(id).is_none() {
                    p.slots.push(Slot {
                        id,
                        kind: Kind::Cli(i, None),
                        terminal_spec: Some(tab),
                        pending_args: None,
                        execution_root: None,
                        collaboration_run: None,
                    });
                }
            } else {
                saved.terminals.get_or_insert_default().push(tab);
            }
        }
        let mut opened = HashSet::new();
        for chat in std::mem::take(&mut saved.gpui_chats) {
            if let Some(id) = &chat.thread
                && (!allowed(id) || !opened.insert(id.clone()))
            {
                continue;
            }
            let directory = chat
                .thread
                .as_ref()
                .and_then(|id| assigned.get(id))
                .and_then(|row| assigned_root(row, &p.root));
            let mut slot = Slot::new(Kind::Chat(Chat {
                agent: chat.agent,
                id: chat.thread,
                draft: chat.draft,
                title: chat.title,
                ..Default::default()
            }));
            slot.execution_root = chat.execution_root.or(directory);
            slot.collaboration_run = chat
                .collaboration_run_id
                .zip(chat.collaboration_task_id)
                .zip(chat.collaboration_agent_id)
                .map(|((run_id, task_id), agent_id)| CollaborationRunLink {
                    run_id,
                    task_id,
                    agent_id,
                    workspace_mode: chat
                        .collaboration_workspace_mode
                        .unwrap_or_else(|| "shared_write".into()),
                    file_write_mode: chat
                        .collaboration_file_write_mode
                        .unwrap_or_else(|| "approval".into()),
                    finished: false,
                });
            if let Ok(id) = Uuid::parse_str(&chat.id)
                && p.slot(id).is_none()
            {
                slot.id = id;
            }
            p.slots.push(slot);
        }
        opened.extend(
            p.slots
                .iter()
                .filter(|s| matches!(s.kind, Kind::Cli(0, _)))
                .filter_map(Slot::conversation_id)
                .map(str::to_owned),
        );
        let by_id: HashMap<_, _> = p.history.iter().map(|r| (r.id.as_str(), r)).collect();
        for id in std::mem::take(&mut saved.threads) {
            if !allowed(&id) || !opened.insert(id.clone()) {
                continue;
            }
            let directory = assigned
                .get(&id)
                .and_then(|row| assigned_root(row, &p.root));
            let chat = by_id.get(id.as_str()).map_or_else(
                || Chat {
                    id: Some(id),
                    ..Default::default()
                },
                |r| Chat::resume(r),
            );
            let mut slot = Slot::new(Kind::Chat(chat));
            slot.execution_root = directory;
            p.slots.push(slot);
        }
        if saved.sidebar_order.as_ref().is_none_or(Vec::is_empty) {
            saved.sidebar_order = saved.tab_order.clone();
        }
        p.selected = [
            saved.selected_terminal.take(),
            saved.selected_thread.take(),
            saved.gpui_selected_chat.take(),
        ]
        .into_iter()
        .flatten()
        .find_map(|key| {
            p.slots
                .iter()
                .find(|slot| slot.key().eq_ignore_ascii_case(&key))
                .or_else(|| {
                    p.slots
                        .iter()
                        .find(|slot| Self::slot_matches_key(slot, &key))
                })
                .map(|slot| slot.id)
        });
        p.split = saved
            .gpui_split
            .take()
            .and_then(|key| Uuid::parse_str(&key).ok())
            .filter(|id| {
                Some(*id) != p.selected
                    && p.slot(*id).is_some_and(|s| matches!(s.kind, Kind::Cli(..)))
            });
        p.split_open = p.split.is_some() && saved.gpui_split_open;
        p.retained = saved;
        p.retained.sidebar_order = Some(p.sidebar_order());
        p.sync_slot_order();
        p
    }

    pub(super) fn snapshot(&self) -> SavedProject {
        let mut result = self.retained.clone();
        result.path = self.root.clone();
        result.gpui_draft = self.draft.clone();
        result.gpui_split = self.split.map(|id| id.to_string());
        result.gpui_split_open = self.split_open;
        let mut rows = self.history.clone();
        rows.extend(result.history_index.take().unwrap_or_default());
        let mut history_ids: HashSet<_> = rows.iter().map(|r| r.id.clone()).collect();
        let mut order = Vec::new();
        for slot in &self.slots {
            let key = slot.key();
            order.push(key.clone());
            let selected = self.selected == Some(slot.id);
            match &slot.kind {
                Kind::Cli(i, _) => {
                    let tab = slot.terminal_spec.clone().unwrap_or_else(|| store::Tab {
                        id: key,
                        tool: TOOLS[*i].0.into(),
                        name: None,
                        metadata: Default::default(),
                    });
                    if selected {
                        result.selected_terminal = Some(tab.id.clone());
                    }
                    result.terminals.get_or_insert_default().push(tab);
                }
                Kind::Chat(c) => {
                    // A submission interrupted before thread/start completed remains editable.
                    let mut draft = c.draft.clone();
                    if c.id.is_none()
                        && draft.is_empty()
                        && let Some((_, text)) =
                            c.messages.iter().rev().find(|(who, _)| who == "你")
                    {
                        draft = text.clone();
                    }
                    result.gpui_chats.push(SavedChat {
                        id: slot.id.to_string(),
                        agent: c.agent,
                        thread: c.id.clone(),
                        draft,
                        title: c.title.clone(),
                        execution_root: slot.execution_root.clone(),
                        collaboration_run_id: slot
                            .collaboration_run
                            .as_ref()
                            .map(|run| run.run_id.clone()),
                        collaboration_task_id: slot
                            .collaboration_run
                            .as_ref()
                            .map(|run| run.task_id.clone()),
                        collaboration_agent_id: slot
                            .collaboration_run
                            .as_ref()
                            .map(|run| run.agent_id.clone()),
                        collaboration_workspace_mode: slot
                            .collaboration_run
                            .as_ref()
                            .map(|run| run.workspace_mode.clone()),
                        collaboration_file_write_mode: slot
                            .collaboration_run
                            .as_ref()
                            .map(|run| run.file_write_mode.clone()),
                    });
                    if let Some(id) = &c.id
                        && c.agent == schedule::Agent::Codex
                    {
                        if selected {
                            result.selected_thread = Some(id.clone());
                        }
                        result.threads.push(id.clone());
                        if history_ids.insert(id.clone()) {
                            rows.insert(
                                0,
                                History {
                                    id: id.clone(),
                                    title: slot.label().to_owned(),
                                    ..Default::default()
                                },
                            );
                        }
                    } else if selected {
                        result.gpui_selected_chat = Some(key);
                    }
                }
            }
        }
        result.history_index = Some(rows);
        result.tab_order = Some(order);
        result.sidebar_order = Some(self.sidebar_order());
        result.gpui_session_groups = self.normalized_groups();
        if let Some(assigned) = result
            .metadata
            .get_mut("assignedThreads")
            .and_then(Value::as_array_mut)
        {
            let current: HashMap<_, _> = self.history.iter().map(|r| (r.id.as_str(), r)).collect();
            for row in assigned {
                if let Some(value) = row["id"].as_str().and_then(|id| current.get(id)) {
                    *row = json!(value);
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn history_merge_preserves_hidden_rows_open_tabs_and_cached_metadata() -> Result<()> {
        let mut project = Project::restore(serde_json::from_value(json!({
            "path": "/tmp", "threads": ["live"], "selectedThread": "live",
            "historyIndex": [
                {"id": "cached", "title": "手工命名", "futureField": true},
                {"id": "other", "title": "其他目录", "cwd": "/var"}
            ],
            "terminals": [{"tool":"codex", "id":Uuid::new_v4().to_string(), "codexSessionID":"cli"}],
            "archivedTerminals": [{"codexSessionID":"old-cli"}],
            "archivedThreads": ["old"], "dismissedThreads": ["closed"],
            "collaborationThreadIDs": ["room"], "movedThreadIDs": ["moved"]
        }))?);
        project.chat_mut().unwrap().draft = "草稿".into();
        let discoveries = [
            "new", "cached", "live", "new", "old", "closed", "room", "moved", "other", "cli",
            "old-cli", "foreign",
        ]
        .into_iter()
        .map(|id| History {
            id: id.into(),
            title: "来自索引".into(),
            metadata: [(
                "cwd".to_owned(),
                json!(if id == "foreign" { "/var" } else { "/tmp" }),
            )]
            .into_iter()
            .collect(),
        })
        .collect::<Vec<_>>();
        assert!(project.merge_history(discoveries.clone()));
        assert!(!project.merge_history(discoveries));
        assert_eq!(project.history.len(), 2);
        assert_eq!(project.history[1].id, "new");
        assert_eq!(project.history[0].title, "手工命名");
        assert_eq!(project.history[0].metadata["futureField"], true);
        assert_eq!(project.slots.len(), 2);
        assert_eq!(project.chat_mut().unwrap().draft, "草稿");
        assert!(
            project
                .snapshot()
                .history_index
                .unwrap()
                .iter()
                .any(|r| r.id == "other")
        );
        Ok(())
    }

    #[test]
    fn imports_metadata_and_dormant_terminals() -> Result<()> {
        let terminal = Uuid::new_v4().to_string().to_uppercase();
        let original = json!({
            "path":"/tmp", "selectedTerminal":terminal,
            "threads":["first","first","moved","room","old","elsewhere"],
            "tabOrder":[terminal,"first"],"sidebarOrder":["first",terminal],
            "terminals":[{"tool":"codex","id":terminal,"name":"编译环境","codexSessionID":"remote","presentation":"console"}],
            "historyIndex":[{"id":"first","title":"历史","cwd":"/tmp","updatedAt":900},
                {"id":"elsewhere","title":"其他项目","cwd":"/var"},{"id":"room","title":"隐藏"}],
            "archivedThreads":["old"],"movedThreadIDs":["moved"],"collaborationThreadIDs":["room"],
            "future":{"field":true}
        });
        let mut p = Project::restore(serde_json::from_value(original.clone())?);
        for _ in 0..2 {
            assert_eq!(p.history.len(), 1);
            assert_eq!(p.slots.len(), 2);
            assert_eq!(p.slots[0].label(), "历史");
            assert_eq!(p.active().unwrap().label(), "编译环境");
            assert!(matches!(p.active().unwrap().kind, Kind::Cli(0, None)));
            let saved = serde_json::to_value(p.snapshot())?;
            for key in [
                "future",
                "archivedThreads",
                "collaborationThreadIDs",
                "terminals",
                "historyIndex",
                "selectedTerminal",
                "sidebarOrder",
            ] {
                assert_eq!(saved[key], original[key], "{key}");
            }
            p = Project::restore(serde_json::from_value(saved)?);
        }
        Ok(())
    }
    #[test]
    fn pending_chat_and_split_survive_until_server_assigns_an_id() {
        let mut p = Project::new("/tmp".into());
        let slot = Slot::new(Kind::Chat(Chat {
            messages: vec![("你".into(), "尚未送达".into())],
            ..Default::default()
        }));
        let term = Slot::new(Kind::Cli(2, None));
        p.draft = "工作区草稿".into();
        p.selected = Some(slot.id);
        p.split = Some(term.id);
        p.split_open = true;
        p.slots.extend([slot, term]);
        let snapshot = p.snapshot();
        assert!(snapshot.threads.is_empty() && snapshot.selected_thread.is_none());
        let mut restored = Project::restore(snapshot);
        assert_eq!(restored.selected, p.selected);
        assert_eq!(restored.draft, p.draft);
        assert_eq!(restored.split, p.split);
        assert!(restored.split_open);
        let c = restored.chat_mut().unwrap();
        assert!(c.id.is_none() && c.tx.is_none() && c.messages.is_empty());
        assert_eq!(c.draft, "尚未送达");
        c.handle(chat::Event::Ready("server-id".into()));
        c.draft = "继续输入".into();
        let snapshot = restored.snapshot();
        assert_eq!(snapshot.selected_thread.as_deref(), Some("server-id"));
        let mut reopened = Project::restore(snapshot);
        assert_eq!(reopened.slots.len(), 2);
        assert_eq!(reopened.selected, p.selected);
        assert_eq!(reopened.chat_mut().unwrap().draft, "继续输入");
    }
}

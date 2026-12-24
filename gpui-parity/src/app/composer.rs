//! Scoped composer completion and bounded attachment preparation.
use super::*;
use std::{ops::Range, path::Path};
pub(super) mod images;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Token {
    pub kind: char,
    pub query: String,
    pub range: Range<usize>,
}
#[derive(Clone)]
pub(super) enum Choice {
    Command(&'static str),
    File(String),
    Skill(chat::Skill),
    Model(String),
    Resume(usize),
}
#[derive(Clone)]
pub(super) struct Suggestion {
    pub name: String,
    pub detail: String,
    pub choice: Choice,
}
#[derive(Default)]
pub(super) struct Picker {
    pub owner: Option<Uuid>,
    pub token: Option<Token>,
    pub files: Vec<String>,
    pub rows: Vec<Suggestion>,
    pub loading: bool,
    pub selected: usize,
    pub filter: usize,
    pub problem: String,
    pub scroll: gpui::UniformListScrollHandle,
    revision: Revision,
}
const COMMANDS: &[(&str, &str)] = &[
    ("model", "选择模型"),
    ("permissions", "权限与安全"),
    ("skills", "选择技能"),
    ("rename", "重命名会话"),
    ("new", "新建会话"),
    ("archive", "归档会话"),
    ("resume", "恢复会话"),
    ("config", "设置"),
    ("agents", "Agent"),
    ("copy", "复制回复"),
    ("export", "导出 Markdown"),
    ("diff", "Git 改动"),
    ("mention", "引用文件"),
    ("status", "会话状态"),
    ("pwd", "项目路径"),
    ("usage", "用量"),
    ("theme", "外观"),
    ("plugins", "插件"),
    ("quit", "关闭"),
    ("exit", "关闭"),
    ("clear", "新建会话"),
];
fn boundary(s: &str) -> bool {
    s.chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || "([{（【，,;；:：、".contains(c))
}
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || "-_.:".contains(c)
}
fn token(s: &str, caret: Range<usize>) -> Option<Token> {
    if !caret.is_empty() || !s.is_char_boundary(caret.start) {
        return None;
    }
    let (start, kind) =
        s[..caret.start]
            .rmatch_indices(['@', '$', '/'])
            .find_map(|(i, value)| {
                let c = value.chars().next()?;
                (if c == '/' { i == 0 } else { boundary(&s[..i]) }).then_some((i, c))
            })?;
    let valid = |c: char| match kind {
        '$' => name_char(c),
        '@' => !c.is_whitespace() && c != '"',
        _ => !c.is_whitespace(),
    };
    let query = &s[start + 1..caret.start];
    if query.len() > 1024 || !query.chars().all(valid) {
        return None;
    }
    let end = caret.start
        + s[caret.start..]
            .find(|c| !valid(c))
            .unwrap_or(s.len() - caret.start);
    if kind == '/' && end != s.len() {
        return None;
    }
    Some(Token {
        kind,
        query: query.into(),
        range: start..end,
    })
}
pub(super) fn references_skill(s: &str, name: &str) -> bool {
    s.match_indices('$').any(|(i, _)| {
        let found = s[i + 1..]
            .split(|c| !name_char(c))
            .next()
            .unwrap_or_default();
        boundary(&s[..i]) && (found == name || found.trim_end_matches(['.', ':']) == name)
    })
}
pub(super) fn reference(path: &Path) -> Result<String> {
    let value = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("文件名不是 UTF-8"))?;
    ensure!(
        !value.is_empty() && !value.chars().any(char::is_control),
        "文件名含控制字符，无法直接插入"
    );
    Ok(
        if value.chars().any(char::is_whitespace) || value.contains(['"', '\\']) {
            format!("@\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            format!("@{value}")
        },
    )
}
fn rank(query: &str, name: &str, detail: &str) -> usize {
    let name = name.trim_start_matches(['$', '/']).to_lowercase();
    if name.starts_with(query) {
        0
    } else if name.contains(query) {
        1
    } else if detail.to_lowercase().contains(query) {
        2
    } else {
        3
    }
}
impl Project {
    pub(super) fn chat(&self) -> Option<&Chat> {
        match &self.active()?.kind {
            Kind::Chat(chat) => Some(chat),
            _ => None,
        }
    }
    fn draft_slot(&mut self) -> Uuid {
        if let Some(id) = self.selected {
            return id;
        }
        let slot = Slot::new(Kind::Chat(Chat {
            draft: std::mem::take(&mut self.draft),
            ..Default::default()
        }));
        let id = slot.id;
        self.slots.push(slot);
        self.selected = Some(id);
        id
    }
}
impl NullwaveApp {
    pub(super) fn chat(&self) -> Option<&Chat> {
        self.project()?.chat()
    }
    pub(super) fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.project_mut()?.chat_mut()
    }
    pub(super) fn composer_active(&self) -> bool {
        self.field == Field::Composer
            && self.panel.is_none()
            && self.marked.is_empty()
            && self.project().is_some_and(|p| {
                !p.files && p.selected.is_some() && p.selected == self.picker.owner
            })
    }
    pub(super) fn refresh_picker(&mut self) {
        if !self.composer_active() {
            return;
        }
        let Some(token) = self.picker.token.as_ref() else {
            return;
        };
        let query = token.query.to_lowercase();
        let mut rows = Vec::new();
        match token.kind {
            '/' => {
                for &(command, detail) in COMMANDS {
                    rows.push(Suggestion {
                        name: format!("/{command}"),
                        detail: detail.into(),
                        choice: Choice::Command(command),
                    });
                }
            }
            '$' | '@' => {
                if token.kind == '@' && self.picker.filter != 2 {
                    rows.extend(self.picker.files.iter().map(|file| Suggestion {
                        name: file.clone(),
                        detail: "文件".into(),
                        choice: Choice::File(file.clone()),
                    }));
                }
                if self.picker.filter != 1
                    && let Some(skills) = self.chat().and_then(|chat| chat.skills.as_ref())
                {
                    rows.extend(
                        skills
                            .iter()
                            .filter(|skill| rank(&query, &skill.name, &skill.detail) < 3)
                            .map(|skill| Suggestion {
                                name: format!("{}{}", "$", skill.name),
                                detail: skill.detail.clone(),
                                choice: Choice::Skill(skill.clone()),
                            }),
                    );
                }
            }
            'm' => {
                if let Some(models) = self.chat().and_then(|chat| chat.models.as_ref()) {
                    rows.extend(models.iter().map(|model| Suggestion {
                        name: model.clone(),
                        detail: "当前会话".into(),
                        choice: Choice::Model(model.clone()),
                    }));
                }
            }
            'r' => {
                if let Some(project) = self.project() {
                    rows.extend(project.history.iter().enumerate().take(100).map(
                        |(index, history)| Suggestion {
                            name: history.title.clone(),
                            detail: history.id.clone(),
                            choice: Choice::Resume(index),
                        },
                    ));
                }
            }
            _ => {}
        }
        if matches!(token.kind, '/' | '$') {
            rows.retain(|row| rank(&query, &row.name, &row.detail) < 3);
            rows.sort_by_cached_key(|row| rank(&query, &row.name, &row.detail));
        }
        rows.truncate(128);
        self.picker.selected = self.picker.selected.min(rows.len().saturating_sub(1));
        self.picker.rows = rows;
    }
    pub(super) fn complete(&mut self, cx: &mut Context<Self>) {
        let selection = self.selected();
        let Some(project) = self.project_mut() else {
            return;
        };
        let draft = project.chat().map_or(&project.draft, |chat| &chat.draft);
        let Some(token) = token(draft, selection) else {
            self.picker = Default::default();
            return;
        };
        let id = project.draft_slot();
        let root = project.session_root().clone();
        let discover_skills = matches!(token.kind, '$' | '@')
            && project.chat().is_some_and(|chat| {
                chat.agent == schedule::Agent::Codex
                    && chat.skills.is_none()
                    && !chat.skills_pending
            });
        let filter = if token.kind == '@' && self.picker.owner == Some(id) {
            self.picker.filter
        } else {
            0
        };
        self.picker = Picker {
            owner: Some(id),
            token: Some(token.clone()),
            filter,
            ..Default::default()
        };
        if discover_skills
            && let Err(error) = self.request_slot(id, Some(Request::Skills(root.clone())), cx)
            && token.kind == '$'
        {
            self.picker.problem = error.to_string();
        }
        self.refresh_picker();
        if token.kind != '@' {
            return;
        }
        self.picker.loading = true;
        let ticket = self.picker.revision.next();
        cx.spawn(async move |app, cx| {
            let background = cx.background_executor();
            background.timer(Duration::from_millis(85)).await;
            if ticket.load(Ordering::Acquire) {
                return;
            }
            let check = ticket.clone();
            let query = token.query;
            let result = background
                .spawn(async move {
                    workbench_core::search::matched_paths(&root, &query, &|| {
                        check.load(Ordering::Acquire)
                    })
                    .map_err(|e| e.to_string())
                })
                .await;
            let _ = app.update(cx, |app, cx| {
                if !app.composer_active() || !app.picker.revision.accepts(&ticket) {
                    return;
                }
                app.picker.loading = false;
                match result {
                    Ok(files) => app.picker.files = files.into_iter().take(80).collect(),
                    Err(error) => app.picker.problem = error,
                }
                app.refresh_picker();
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn picker_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if !self.composer_active() {
            return false;
        }
        let count = self.picker.rows.len();
        match key {
            "escape" => self.picker = Default::default(),
            "up" | "down" if count > 0 => {
                self.picker.selected =
                    (self.picker.selected + if key == "up" { count - 1 } else { 1 }) % count;
                self.picker
                    .scroll
                    .scroll_to_item(self.picker.selected, gpui::ScrollStrategy::Nearest);
            }
            "left" | "right"
                if self
                    .picker
                    .token
                    .as_ref()
                    .is_some_and(|token| token.kind == '@') =>
            {
                self.picker.filter = (self.picker.filter + if key == "left" { 2 } else { 1 }) % 3;
                self.refresh_picker();
            }
            "enter" | "tab" => self.accept_choice(self.picker.selected, cx),
            _ => return false,
        }
        true
    }
    pub(super) fn accept_choice(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self.composer_active() {
            return;
        }
        let Some(row) = self.picker.rows.get(index).cloned() else {
            return;
        };
        let Some(token) = self.picker.token.clone() else {
            return;
        };
        match row.choice {
            Choice::Command(command) => {
                if let Some(chat) = self.chat_mut() {
                    chat.draft.clear()
                }
                self.picker = Default::default();
                self.run_slash(command, cx);
                return;
            }
            Choice::Model(model) => {
                if let Some(chat) = self.chat_mut() {
                    chat.model = Some(model.clone());
                    self.notice = format!("当前模型 · {model}")
                }
                self.picker = Default::default();
                return;
            }
            Choice::Resume(index) => {
                if let Some(project) = self.current
                    && self.projects[project]
                        .history
                        .get(index)
                        .is_some_and(|h| h.id == row.detail)
                {
                    self.resume(project, index, cx)
                }
                self.picker = Default::default();
                return;
            }
            Choice::Skill(skill) => {
                let Some(chat) = self.chat_mut() else { return };
                chat.selected_skills.retain(|old| old.name != skill.name);
                chat.selected_skills.push(skill.clone());
                self.replace_token(token, format!("{}{} ", "$", skill.name));
            }
            Choice::File(file) => match reference(Path::new(&file)) {
                Ok(value) => self.replace_token(token, format!("{value} ")),
                Err(error) => self.notice = error.to_string(),
            },
        }
    }
    fn replace_token(&mut self, token: Token, replacement: String) {
        let Some(chat) = self.chat_mut() else { return };
        if chat.draft.get(token.range.clone()).is_none()
            || chat.draft.len() - token.range.len() + replacement.len() > 65536
        {
            self.notice = "草稿已变更或超过 64 KiB".into();
            return;
        }
        let cursor = token.range.start + replacement.len();
        chat.draft.replace_range(token.range, &replacement);
        self.selection = cursor..cursor;
        self.picker = Picker::default();
    }
    fn run_slash(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project() else {
            return;
        };
        let Some(id) = project.selected else { return };
        let Some(chat) = project.chat() else { return };
        match command {
            "new" | "clear" => self.act(Action::NewChat, cx),
            "quit" | "exit" => self.act(Action::CloseTab, cx),
            "archive" => self.act(Action::ArchiveSlot(id), cx),
            "diff" => self.act(Action::Changes, cx),
            "usage" => self.act(Action::Panel(Panel::Usage), cx),
            "rename" => self.rename_session(),
            "config" | "permissions" | "agents" | "theme" | "plugins" => {
                self.settings_section = match command {
                    "agents" => SettingsSection::Agents,
                    "plugins" => SettingsSection::Plugins,
                    "permissions" => SettingsSection::Permissions,
                    "config" => SettingsSection::Workspace,
                    _ => SettingsSection::Appearance,
                };
                self.show_settings(cx);
            }
            "mention" | "skills" => {
                self.append_composer_hint(if command == "mention" { "@" } else { "$" }, cx)
            }
            "model" | "resume" => {
                let load = command == "model" && chat.models.is_none() && !chat.models_pending;
                self.picker = Picker {
                    owner: Some(id),
                    token: Some(Token {
                        kind: if command == "model" { 'm' } else { 'r' },
                        query: String::new(),
                        range: 0..0,
                    }),
                    ..Default::default()
                };
                if load && let Err(e) = self.request_slot(id, Some(Request::Models), cx) {
                    self.picker.problem = e.to_string();
                }
                self.refresh_picker();
            }
            "status" => {
                self.notice = format!(
                    "{} · {} · {} Token",
                    chat.model.as_deref().unwrap_or(chat.agent.title()),
                    if chat.busy { "执行中" } else { "就绪" },
                    chat.tokens
                )
            }
            "pwd" => self.notice = project.session_root().display().to_string(),
            "copy" | "export" => {
                let value = if command == "copy" {
                    chat.messages
                        .iter()
                        .rev()
                        .find(|(r, _)| matches!(r.as_str(), "Codex" | "Claude Code"))
                        .map(|(_, s)| s.clone())
                        .unwrap_or_default()
                } else {
                    chat.messages
                        .iter()
                        .map(|(role, text)| format!("## {role}\n\n{text}"))
                        .collect::<Vec<_>>()
                        .join("\n\n")
                };
                if !value.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(value));
                    self.notice = "已复制".into()
                }
            }
            _ => {}
        }
    }
    pub(super) fn submit_composer(&mut self, queue: bool, cx: &mut Context<Self>) {
        let Some(project) = self.project_mut() else {
            return;
        };
        if project.selected.is_none() && project.draft.trim().is_empty() {
            return;
        }
        let id = project.draft_slot();
        let Some(chat) = project.chat_mut() else {
            return;
        };
        if !chat.writable() {
            self.notice = "会话只读，请先重试写入连接".into();
            return;
        }
        if chat.preparing {
            self.notice = "正在准备图片".into();
            return;
        }
        if chat.images.is_empty()
            && let Some(command) = chat.draft.trim().strip_prefix('/')
            && let Some(&(command, _)) = COMMANDS.iter().find(|(name, _)| *name == command)
        {
            chat.draft.clear();
            self.picker = Picker::default();
            self.run_slash(command, cx);
            return;
        }
        let submission = chat.submission();
        if submission.text.is_empty() && submission.images.is_empty() {
            return;
        }
        let result = if chat.busy {
            if queue {
                chat.enqueue()
            } else if chat.turn.is_some() && chat.agent == schedule::Agent::Codex {
                self.request_slot(
                    id,
                    Some(Request::Steer {
                        id: Uuid::new_v4().to_string(),
                        message: submission,
                    }),
                    cx,
                )
                .map(|_| self.chat_mut().unwrap().clear_draft())
            } else {
                chat.enqueue()
            }
        } else if queue {
            chat.enqueue()
        } else {
            self.request_slot(id, Some(Request::Compose(submission)), cx)
                .map(|_| self.chat_mut().unwrap().clear_draft())
        };
        if let Err(error) = result {
            self.notice = error.to_string()
        } else {
            self.selection = 0..0;
            self.picker = Picker::default();
            self.notice.clear()
        }
        cx.notify();
    }
    pub(super) fn answer(&mut self, cx: &mut Context<Self>) {
        let Some(question) = self.chat().and_then(|chat| chat.questions.front()) else {
            return;
        };
        if let Some(answers) = question.answers() {
            self.chat_request(Some(Request::Answer(question.id.clone(), answers)), cx);
            self.focus(Field::Composer);
        } else {
            self.notice = "请回答所有问题".into()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_boundaries() {
        for value in ["你好 $review", "提及 @src/app", "/diff"] {
            assert!(token(value, value.len()..value.len()).is_some())
        }
        for value in ["a@b", "x$y", "/new arg", "汉 /diff", "@\"x y\""] {
            assert!(token(value, value.len()..value.len()).is_none())
        }
        let value = "看 @src/old 后";
        let caret = "看 @src".len();
        let found = token(value, caret..caret).unwrap();
        assert_eq!(&value[found.range], "@src/old");
        assert!(token(value, 0..caret).is_none());
        assert!(references_skill("$review. 下一个", "review"));
    }
    #[test]
    fn quoted_path_and_control_character() {
        assert_eq!(
            reference(Path::new("a b/c\"d\\e")).unwrap(),
            "@\"a b/c\\\"d\\\\e\""
        );
        assert!(reference(Path::new("a\nb")).is_err());
    }
}

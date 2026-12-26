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
    Worktree(PathBuf),
    File(String),
    Skill(chat::Skill),
    Model(ModelChoice),
    ModelEffort {
        model: String,
        effort: String,
        can_change_default: bool,
    },
    ModelMoreReasoning {
        model: String,
        efforts: Vec<(String, String)>,
        current_effort: Option<String>,
        can_change_default: bool,
    },
    ModelScope {
        model: String,
        effort: String,
        scope: ModelScope,
    },
    Settings(serde_json::Value),
    Feature {
        name: String,
        enabled: bool,
    },
    Resume(usize),
}

fn worktree_switch_block_reason(
    busy: bool,
    has_thread: bool,
    current: &Path,
    requested: &Path,
) -> Option<&'static str> {
    if busy {
        Some("当前会话正在运行，请在本轮结束后切换工作目录")
    } else if has_thread && current != requested {
        // App-server threads retain the cwd they were created with. Resuming
        // one from another directory fails validation in the chat transport.
        Some("已启动会话的工作目录固定，请新建会话后再切换工作树")
    } else {
        None
    }
}
#[derive(Clone, Copy)]
pub(super) enum ModelScope {
    Session,
    Defaults,
    Plan,
    AllModesAndPlan,
}
#[derive(Clone, Copy)]
enum DefaultScope {
    Models,
    Plan,
    AllModesAndPlan,
}
#[derive(Clone)]
pub(super) struct ModelChoice {
    id: String,
    display_name: String,
    efforts: Vec<(String, String)>,
    current_effort: Option<String>,
    can_change_default: bool,
}
#[derive(Clone)]
enum ServerAction {
    ModelProviders,
    Models {
        can_change_default: bool,
    },
    Permissions,
    Plan,
    Experimental,
    FeatureSet {
        name: String,
        enabled: bool,
    },
    UpdateSettings {
        settings: Value,
    },
    ApplySessionThenDefaults {
        settings: Value,
        model: String,
        effort: String,
        scope: DefaultScope,
    },
    DefaultsSaved {
        model: String,
        effort: String,
    },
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
    pub title: String,
    pub token: Option<Token>,
    pub files: Vec<String>,
    pub rows: Vec<Suggestion>,
    pub loading: bool,
    pub selected: usize,
    // Only pin an explicit keyboard choice. While waiting for file results,
    // the default first row must still follow the highest-ranked match.
    navigated: bool,
    pub filter: usize,
    pub problem: String,
    server_token: Option<String>,
    server_action: Option<ServerAction>,
    pub scroll: gpui::UniformListScrollHandle,
    revision: Revision,
}
fn boundary(s: &str) -> bool {
    s.chars()
        .next_back()
        .is_none_or(|c| c.is_whitespace() || "([{（【，,;；:：、".contains(c))
}
// Chinese prose commonly has no space between an ideograph and a mention.
fn cjk_prefix(s: &str) -> bool {
    matches!(
        s.chars().next_back(),
        Some('\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}')
    )
}
fn file_delimiter(c: char) -> bool {
    c.is_whitespace() || "\"，。！？；：、（）【】《》".contains(c)
}
fn name_char(c: char) -> bool {
    c.is_alphanumeric() || "-_.:".contains(c)
}
// App-server does not expose a slash-command catalog. This list mirrors the
// command entry points surfaced by the Codex composer. Server-backed choices
// inside those commands are requested separately and rendered from their RPC
// responses.
const COMMANDS: &[(&str, &str)] = &[
    ("model", "choose a model and reasoning effort"),
    ("presets", "save and run prompts or slash commands"),
    (
        "daybreak",
        "manage Daybreak access for eligible accounts and models",
    ),
    ("ide", "include the current IDE selection and open files"),
    ("permissions", "choose what Codex can do"),
    ("keymap", "customize TUI keyboard shortcuts"),
    ("vim", "toggle Vim mode in the composer"),
    ("experimental", "enable or disable experimental features"),
    (
        "approve",
        "allow one retry after a recent auto-review denial",
    ),
    ("memories", "configure how Codex uses and creates memories"),
    ("skills", "choose a skill for this task"),
    (
        "import",
        "import Claude Code settings, project and recent chats",
    ),
    ("hooks", "inspect and manage lifecycle hooks"),
    ("review", "choose changes or a commit to review"),
    ("rename", "rename this conversation"),
    ("new", "start a new conversation"),
    ("archive", "archive this conversation"),
    ("delete", "permanently delete this conversation"),
    ("resume", "continue a saved conversation"),
    ("fork", "branch off from this conversation"),
    ("worktree", "为当前会话选择项目主目录或 Git 工作树"),
    ("app", "continue this conversation in the Codex desktop app"),
    ("init", "create project instructions in AGENTS.md"),
    ("compact", "summarize the conversation to free up context"),
    ("config", "edit Codex preferences"),
    ("recap", "summarize the current conversation"),
    (
        "plan",
        "switch to Plan mode when collaboration modes are enabled",
    ),
    (
        "voice",
        "start, stop or configure voice in supported conversations",
    ),
    (
        "goal",
        "set or inspect a long-running goal when goals are enabled",
    ),
    ("agents", "open the agent command center"),
    ("dot", "open your Dot conversation when enabled"),
    ("side", "start a side conversation"),
    ("btw", "start a side conversation"),
    ("copy", "copy all or part of the last response"),
    ("export", "export this conversation as Markdown"),
    ("raw", "toggle raw scrollback for easier text selection"),
    ("tui", "set the TUI mode for the next launch"),
    ("diff", "show Git changes, including untracked files"),
    ("mention", "reference a file in your message"),
    ("status", "inspect session settings and token usage"),
    ("daemon", "manage the local background server"),
    ("rc", "configure remote control of the local server"),
    ("warnings", "inspect saved warnings and diagnostics"),
    ("cd", "change the working directory"),
    ("pwd", "show the working directory"),
    (
        "usage",
        "view usage and limit resets with a ChatGPT account",
    ),
    (
        "debug-config",
        "inspect configuration layers and requirements",
    ),
    ("title", "choose the fields shown in the terminal title"),
    ("statusline", "choose the fields shown in the status line"),
    ("theme", "select a syntax highlighting theme"),
    (
        "pets",
        "choose or hide a terminal pet when pets are enabled",
    ),
    ("mcp", "list MCP tools or sign in to an MCP server"),
    ("apps", "manage apps when connectors are enabled"),
    (
        "plugins",
        "browse plugins when the plugins feature is enabled",
    ),
    ("logout", "sign out of Codex"),
    ("quit", "exit Codex"),
    ("exit", "exit Codex"),
    ("feedback", "send diagnostic logs or save them as a ZIP"),
    ("ps", "list background terminals"),
    ("stop", "stop all background terminals"),
    ("clear", "clear the terminal and start a new conversation"),
    ("subagents", "switch between subagents in this conversation"),
];
fn token(s: &str, caret: Range<usize>) -> Option<Token> {
    if caret.start != caret.end || !s.is_char_boundary(caret.start) {
        return None;
    }
    // Search only the current line, bounded by the path search query budget
    // (1024 bytes, doubled for escaping). Never scan the whole pasted draft.
    let at = caret.start;
    let left = s.ceil_char_boundary(at.saturating_sub(2051));
    let right = s.floor_char_boundary((at + 2052).min(s.len()));
    let start_of_line = s[left..at]
        .rfind(['\r', '\n'])
        .map_or(left, |i| left + i + 1);
    let end_of_line = s[at..right].find(['\r', '\n']).map_or(right, |i| at + i);
    let before = &s[start_of_line..at];
    let after = &s[at..end_of_line];
    for (offset, _) in before.rmatch_indices("@\"") {
        let start = start_of_line + offset;
        if !boundary(&s[..start]) && !cjk_prefix(&s[..start]) {
            continue;
        }
        let mut query = String::new();
        let mut escaped = false;
        let mut end = end_of_line;
        for (i, ch) in s[start + 2..end_of_line].char_indices() {
            let pos = start + 2 + i;
            if escaped {
                if pos < at {
                    if !matches!(ch, '\\' | '"') {
                        query.push('\\');
                    }
                    query.push(ch);
                }
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                end = pos + 1;
                break;
            } else if pos < at {
                query.push(ch);
            }
        }
        if at <= end && query.len() <= 1024 && (end < right || right == s.len()) {
            return Some(Token {
                kind: '@',
                query,
                range: start..end,
            });
        }
    }
    let (start, kind) = before
        .rmatch_indices(['@', '$', '/'])
        .find_map(|(i, value)| {
            let start = start_of_line + i;
            let kind = value.chars().next()?;
            let allowed = if kind == '/' {
                (start_of_line > left || left == 0) && s[start_of_line..start].trim().is_empty()
            } else {
                boundary(&s[..start]) || (kind == '@' && cjk_prefix(&s[..start]))
            };
            allowed.then_some((start, kind))
        })?;
    let valid = |c: char| match kind {
        '$' => name_char(c),
        '@' => !file_delimiter(c),
        _ => c.is_ascii_alphabetic(),
    };
    let query = &s[start + 1..caret.start];
    if query.len() > 1024 || !query.chars().all(valid) {
        return None;
    }
    let end = at + after.find(|c| !valid(c)).unwrap_or(after.len());
    if (kind == '/' && !s[end..end_of_line].trim().is_empty()) || (end == right && right < s.len())
    {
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
        if value.chars().any(file_delimiter) || value.contains('\\') {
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
    pub(super) fn choose_worktree(&mut self, cx: &mut Context<Self>) {
        if self
            .project()
            .is_some_and(|project| project.selected.is_some())
        {
            self.run_slash("worktree", cx);
            cx.notify();
        }
    }

    pub(super) fn chat(&self) -> Option<&Chat> {
        self.project()?.chat()
    }
    pub(super) fn chat_mut(&mut self) -> Option<&mut Chat> {
        self.project_mut()?.chat_mut()
    }
    pub(super) fn composer_active(&self) -> bool {
        self.field == Field::Composer
            && self.picker.token.as_ref().is_some_and(|t| t.kind != '!')
            && self.gallery.is_none()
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
            '/' => rows.extend(
                COMMANDS
                    .iter()
                    .filter(|(command, _)| !matches!(*command, "apps" | "debug-config"))
                    .map(|(command, detail)| Suggestion {
                        name: format!("/{command}"),
                        detail: (*detail).into(),
                        choice: Choice::Command(command),
                    }),
            ),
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
        let previous = self
            .picker
            .rows
            .get(self.picker.selected)
            .filter(|_| self.picker.navigated);
        let selected = previous
            .and_then(|item| {
                rows.iter()
                    .position(|r| r.name == item.name && r.detail == item.detail)
            })
            .unwrap_or(0);
        if self.picker.selected != selected {
            self.picker.selected = selected;
            self.picker
                .scroll
                .scroll_to_item(selected, gpui::ScrollStrategy::Nearest);
        }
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
        if self.picker.owner == Some(id) && self.picker.token.as_ref() == Some(&token) {
            return;
        }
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
    pub(super) fn filter_picker(&mut self, filter: usize) {
        self.picker.filter = filter;
        self.picker.selected = 0;
        self.picker.navigated = false;
        self.picker.scroll = Default::default();
        self.refresh_picker();
    }
    pub(super) fn picker_waiting(&self) -> bool {
        let kind = self.picker.token.as_ref().map(|t| t.kind);
        (self.picker.loading && self.picker.filter != 2)
            || self.chat().is_some_and(|chat| match kind {
                Some('$') => chat.skills_pending,
                Some('@') => self.picker.filter == 2 && chat.skills_pending,
                _ => false,
            })
    }
    fn set_server_menu(&mut self, owner: Uuid, title: &str, rows: Vec<Suggestion>) {
        self.picker = Picker {
            owner: Some(owner),
            title: title.to_owned(),
            token: Some(Token {
                kind: 's',
                query: String::new(),
                range: 0..0,
            }),
            rows,
            ..Default::default()
        };
        self.notice.clear();
    }
    fn request_composer_rpc(
        &mut self,
        owner: Uuid,
        method: &str,
        params: Value,
        action: ServerAction,
        cx: &mut Context<Self>,
    ) {
        if self.picker.owner != Some(owner) || self.picker.token.is_none() {
            self.set_server_menu(owner, "", Vec::new());
        }
        let token = Uuid::new_v4().to_string();
        self.picker.server_token = Some(token.clone());
        self.picker.server_action = Some(action);
        self.picker.loading = true;
        self.picker.problem.clear();
        self.picker.rows.clear();
        if let Err(error) = self.request_slot(
            owner,
            Some(Request::ComposerRpc {
                token,
                method: method.into(),
                params,
            }),
            cx,
        ) {
            self.picker.loading = false;
            self.picker.problem = error.to_string();
        }
        cx.notify();
    }
    pub(super) fn resolve_composer_response(
        &mut self,
        owner: Uuid,
        token: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .room_model_request
            .as_ref()
            .is_some_and(|(expected_owner, expected_token)| {
                *expected_owner == owner && expected_token == &token
            })
        {
            let response = self
                .projects
                .iter_mut()
                .find(|project| project.slot(owner).is_some())
                .and_then(|project| project.slot_mut(owner))
                .and_then(|slot| match &mut slot.kind {
                    Kind::Chat(chat) => chat.composer_responses.remove(&token),
                    _ => None,
                });
            self.room_model_request = None;
            self.room_model_loading = false;
            if self.panel == Some(Panel::Room)
                && self.room_invite_form
                && let Some(response) = response
            {
                match response {
                    Ok(pages) => {
                        self.room_model_options = pages
                            .iter()
                            .flat_map(|page| page["data"].as_array().into_iter().flatten())
                            .filter(|item| item["model"].as_str().or(item["id"].as_str()).is_some())
                            .take(200)
                            .cloned()
                            .collect();
                        if self.room_model_options.is_empty() {
                            self.room_model_error = Some("app-server 没有返回可用模型".into());
                        } else {
                            self.room_model_error = None;
                        }
                    }
                    Err(problem) => self.room_model_error = Some(problem),
                }
            }
            cx.notify();
            return;
        }
        if self.picker.owner != Some(owner) || self.picker.server_token.as_deref() != Some(&token) {
            return;
        }
        let response = self
            .projects
            .iter_mut()
            .find(|project| project.slot(owner).is_some())
            .and_then(|project| project.slot_mut(owner))
            .and_then(|slot| match &mut slot.kind {
                Kind::Chat(chat) => chat.composer_responses.remove(&token),
                _ => None,
            });
        let Some(response) = response else { return };
        let Some(action) = self.picker.server_action.take() else {
            self.picker.loading = false;
            return;
        };
        self.picker.server_token = None;
        match response {
            Err(problem) => {
                self.picker.loading = false;
                self.picker.problem = problem;
            }
            Ok(pages) => {
                let records = pages
                    .iter()
                    .flat_map(|page| page["data"].as_array().into_iter().flatten().cloned())
                    .collect::<Vec<_>>();
                match action {
                    ServerAction::ModelProviders => {
                        let default_provider = pages
                            .first()
                            .and_then(|page| page["defaultProviderId"].as_str())
                            .map(str::to_owned);
                        let current_provider = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.model_provider.clone());
                        let can_change_default = pages
                            .first()
                            .is_some_and(|page| page["canChangeDefault"] == true)
                            && current_provider.is_some()
                            && current_provider == default_provider;
                        let mut params = json!({"limit":100});
                        if let Some(provider) = current_provider {
                            params["modelProvider"] = json!(provider);
                        }
                        self.request_composer_rpc(
                            owner,
                            "model/list",
                            params,
                            ServerAction::Models { can_change_default },
                            cx,
                        );
                    }
                    ServerAction::Models { can_change_default } => {
                        self.picker.title = "/model".into();
                        let current_model = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.model.clone());
                        let current_effort = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.effort.clone());
                        self.picker.rows = records
                            .into_iter()
                            .filter_map(|item| {
                                let id = item["model"].as_str().or(item["id"].as_str())?;
                                let name = item["displayName"].as_str().unwrap_or(id).to_owned();
                                let description =
                                    item["description"].as_str().unwrap_or_default().to_owned();
                                let efforts = item["supportedReasoningEfforts"]
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|effort| {
                                        let id = effort["reasoningEffort"].as_str()?;
                                        Some((
                                            id.to_owned(),
                                            effort["description"]
                                                .as_str()
                                                .unwrap_or_default()
                                                .to_owned(),
                                        ))
                                    })
                                    .collect::<Vec<_>>();
                                let efforts = if efforts.is_empty() {
                                    item["defaultReasoningEffort"]
                                        .as_str()
                                        .map(|effort| vec![(effort.to_owned(), String::new())])
                                        .unwrap_or_default()
                                } else {
                                    efforts
                                };
                                let detail = if current_model.as_deref() == Some(id) {
                                    ["当前模型", description.as_str()]
                                        .into_iter()
                                        .filter(|value| !value.is_empty())
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                } else {
                                    description.clone()
                                };
                                Some(Suggestion {
                                    name: name.clone(),
                                    detail,
                                    choice: Choice::Model(ModelChoice {
                                        id: id.into(),
                                        display_name: name,
                                        efforts,
                                        current_effort: (current_model.as_deref() == Some(id))
                                            .then(|| current_effort.clone())
                                            .flatten(),
                                        can_change_default,
                                    }),
                                })
                            })
                            .collect();
                        self.picker.loading = false;
                        self.picker.problem.clear();
                    }
                    ServerAction::Permissions => {
                        self.picker.title = "/permissions".into();
                        let current = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.permissions.clone());
                        self.picker.rows = records
                            .into_iter()
                            .filter_map(|item| {
                                let id = item["id"].as_str()?.to_owned();
                                let description =
                                    item["description"].as_str().unwrap_or_default().to_owned();
                                let detail = if current.as_deref() == Some(&id) {
                                    ["当前权限配置", description.as_str()]
                                        .into_iter()
                                        .filter(|value| !value.is_empty())
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                } else {
                                    description
                                };
                                Some(Suggestion {
                                    name: id.clone(),
                                    detail,
                                    choice: Choice::Settings(json!({"permissions":id})),
                                })
                            })
                            .collect();
                        self.picker.loading = false;
                        self.picker.problem.clear();
                    }
                    ServerAction::Plan => {
                        self.picker.title = "/plan".into();
                        let current = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.collaboration_mode.clone())
                            .and_then(|mode| mode["mode"].as_str().map(str::to_owned))
                            .unwrap_or_else(|| "default".into());
                        self.picker.rows = records
                            .into_iter()
                            .filter_map(|item| {
                                let mode = item["mode"].as_str().or(item["id"].as_str())?;
                                let name = item["name"].as_str().unwrap_or(mode).to_owned();
                                let description =
                                    item["description"].as_str().unwrap_or_default().to_owned();
                                let detail = if mode == current {
                                    ["当前模式", description.as_str()]
                                        .into_iter()
                                        .filter(|value| !value.is_empty())
                                        .collect::<Vec<_>>()
                                        .join(" · ")
                                } else {
                                    description
                                };
                                Some(Suggestion {
                                    name,
                                    detail,
                                    choice: Choice::Settings(
                                        json!({"collaborationMode":{"mode":mode}}),
                                    ),
                                })
                            })
                            .collect();
                        self.picker.loading = false;
                        self.picker.problem.clear();
                    }
                    ServerAction::Experimental => {
                        self.picker.title = "/experimental".into();
                        self.picker.rows = records
                            .into_iter()
                            .filter_map(|item| {
                                let name = item["name"].as_str()?.to_owned();
                                let enabled = item["enabled"].as_bool()?;
                                let display = item["displayName"].as_str().unwrap_or(&name);
                                Some(Suggestion {
                                    name: format!(
                                        "{} {display}",
                                        if enabled { "[x]" } else { "[ ]" }
                                    ),
                                    detail: item["description"]
                                        .as_str()
                                        .unwrap_or_default()
                                        .to_owned(),
                                    choice: Choice::Feature {
                                        name,
                                        enabled: !enabled,
                                    },
                                })
                            })
                            .collect();
                        self.picker.loading = false;
                        self.picker.problem.clear();
                    }
                    ServerAction::FeatureSet { name, enabled } => {
                        let mut params = json!({"limit":100});
                        if let Some(thread) = self
                            .projects
                            .iter()
                            .find(|project| project.slot(owner).is_some())
                            .and_then(Project::chat)
                            .and_then(|chat| chat.id.as_ref())
                        {
                            params["threadId"] = json!(thread);
                        }
                        self.notice =
                            format!("{} {}", name, if enabled { "已启用" } else { "已关闭" });
                        self.request_composer_rpc(
                            owner,
                            "experimentalFeature/list",
                            params,
                            ServerAction::Experimental,
                            cx,
                        );
                    }
                    ServerAction::UpdateSettings { settings } => {
                        if let Some(chat) = self.chat_mut() {
                            if let Some(model) = settings["model"].as_str() {
                                chat.model = Some(model.to_owned());
                                chat.reported_model = Some(model.to_owned());
                            }
                            if let Some(effort) = settings["effort"].as_str() {
                                chat.effort = Some(effort.to_owned());
                            }
                            if let Some(permissions) = settings["permissions"].as_str() {
                                chat.permissions = Some(permissions.to_owned());
                            }
                            if let Some(mode) = settings.get("collaborationMode") {
                                chat.collaboration_mode = Some(mode.clone());
                            }
                        }
                        self.picker.loading = false;
                        self.picker = Picker::default();
                        self.notice = "已更新当前会话设置".into();
                    }
                    ServerAction::ApplySessionThenDefaults {
                        settings,
                        model,
                        effort,
                        scope,
                    } => {
                        if let Some(chat) = self.chat_mut() {
                            chat.model = Some(model.clone());
                            chat.reported_model = Some(model.clone());
                            chat.effort = Some(effort.clone());
                            if let Some(mode) = settings.get("collaborationMode") {
                                chat.collaboration_mode = Some(mode.clone());
                            }
                        }
                        let mut edits = Vec::new();
                        match scope {
                            DefaultScope::Models => {
                                edits.push(json!({"keyPath":"model","mergeStrategy":"replace","value":model}));
                                edits.push(json!({"keyPath":"model_reasoning_effort","mergeStrategy":"replace","value":effort}));
                            }
                            DefaultScope::Plan => {
                                edits.push(json!({"keyPath":"plan_mode_reasoning_effort","mergeStrategy":"replace","value":effort}));
                            }
                            DefaultScope::AllModesAndPlan => {
                                edits.push(json!({"keyPath":"model","mergeStrategy":"replace","value":model}));
                                edits.push(json!({"keyPath":"model_reasoning_effort","mergeStrategy":"replace","value":effort}));
                                edits.push(json!({"keyPath":"plan_mode_reasoning_effort","mergeStrategy":"replace","value":effort}));
                            }
                        }
                        self.request_composer_rpc(
                            owner,
                            "config/batchWrite",
                            json!({"edits":edits,"reloadUserConfig":true}),
                            ServerAction::DefaultsSaved { model, effort },
                            cx,
                        );
                    }
                    ServerAction::DefaultsSaved { model, effort } => {
                        self.picker.loading = false;
                        self.picker = Picker::default();
                        self.notice = format!("已更新当前会话和默认模型 · {model} · {effort}");
                    }
                }
            }
        }
        cx.notify();
    }
    pub(super) fn picker_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if !self.composer_active() {
            return false;
        }
        let count = self.picker.rows.len();
        match key {
            "escape" => self.picker = Default::default(),
            "left" | "right" if self.picker.token.as_ref().is_some_and(|t| t.kind == '@') => {
                self.filter_picker((self.picker.filter + if key == "left" { 2 } else { 1 }) % 3);
            }
            "up" | "down" if count > 0 => {
                self.picker.navigated = true;
                self.picker.selected =
                    (self.picker.selected + if key == "up" { count - 1 } else { 1 }) % count;
                self.picker
                    .scroll
                    .scroll_to_item(self.picker.selected, gpui::ScrollStrategy::Nearest);
            }
            "enter" | "tab" if count > 0 => self.accept_choice(self.picker.selected, cx),
            "enter" | "tab" if self.picker_waiting() => return true,
            "enter" | "tab" if self.picker.token.as_ref().is_some_and(|t| t.kind == 'r') => {
                self.picker = Default::default()
            }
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
        let Some(active) = self.picker.token.clone() else {
            return;
        };
        if matches!(active.kind, '/' | '@' | '$')
            && self.chat().is_none_or(|c| {
                !c.writable() || token(&c.draft, self.selected()).as_ref() != Some(&active)
            })
        {
            self.picker = Picker::default();
            return;
        }
        match row.choice {
            Choice::Command(command) => {
                self.replace_token(active, String::new());
                self.run_slash(command, cx);
                return;
            }
            Choice::Worktree(path) => {
                let Some(owner) = self.picker.owner else {
                    return;
                };
                let Some(project) = self.project_mut() else {
                    return;
                };
                let project_root = project.root.clone();
                let Some(slot) = project.slot_mut(owner) else {
                    return;
                };
                let busy = matches!(&slot.kind, Kind::Chat(chat) if chat.busy);
                let has_thread = matches!(&slot.kind, Kind::Chat(chat) if chat.id.is_some());
                let current_root = slot.execution_root.as_deref().unwrap_or(&project_root);
                if let Some(reason) =
                    worktree_switch_block_reason(busy, has_thread, current_root, &path)
                {
                    self.notice = reason.into();
                } else if path == project_root {
                    slot.execution_root = None;
                    self.notice = "当前会话已使用项目主目录".into();
                } else {
                    slot.execution_root = Some(path.clone());
                    self.notice = format!("当前会话将使用工作树 · {}", path.display());
                }
                self.picker = Picker::default();
                cx.notify();
                return;
            }
            Choice::Model(model) => {
                if model.efforts.is_empty() {
                    if !self.can_update_thread_settings() {
                        return;
                    }
                    self.request_composer_rpc(
                        self.picker.owner.unwrap(),
                        "thread/settings/update",
                        json!({"threadId":self.chat().and_then(|chat| chat.id.clone()),"model":model.id}),
                        ServerAction::UpdateSettings { settings: json!({"model":model.id}) },
                        cx,
                    );
                } else {
                    self.picker.title = format!("Reasoning effort · {}", model.display_name);
                    let advanced = model
                        .efforts
                        .iter()
                        .filter(|(id, _)| {
                            matches!(id.to_ascii_lowercase().as_str(), "max" | "ultra")
                        })
                        .cloned()
                        .collect::<Vec<_>>();
                    let ordinary = model
                        .efforts
                        .iter()
                        .filter(|(id, _)| {
                            !matches!(id.to_ascii_lowercase().as_str(), "max" | "ultra")
                        })
                        .map(|(effort, description)| Suggestion {
                            name: effort.clone(),
                            detail: if model.current_effort.as_deref() == Some(effort) {
                                ["当前档位", description.as_str()]
                                    .into_iter()
                                    .filter(|v| !v.is_empty())
                                    .collect::<Vec<_>>()
                                    .join(" · ")
                            } else {
                                description.clone()
                            },
                            choice: Choice::ModelEffort {
                                model: model.id.clone(),
                                effort: effort.clone(),
                                can_change_default: model.can_change_default,
                            },
                        })
                        .collect::<Vec<_>>();
                    self.picker.rows = ordinary;
                    if !advanced.is_empty() {
                        self.picker.rows.push(Suggestion {
                            name: "More reasoning".into(),
                            detail: "Advanced reasoning choices".into(),
                            choice: Choice::ModelMoreReasoning {
                                model: model.id,
                                efforts: advanced,
                                current_effort: model.current_effort,
                                can_change_default: model.can_change_default,
                            },
                        });
                    }
                    self.picker.token = Some(Token {
                        kind: 's',
                        query: String::new(),
                        range: 0..0,
                    });
                    self.picker.selected = 0;
                }
                return;
            }
            Choice::ModelEffort {
                model,
                effort,
                can_change_default,
            } => {
                let in_plan_mode = self.chat().is_some_and(|chat| {
                    chat.collaboration_mode
                        .as_ref()
                        .and_then(|mode| mode["mode"].as_str())
                        == Some("plan")
                        && chat.model.as_deref() == Some(model.as_str())
                });
                if in_plan_mode && can_change_default {
                    self.picker.title = "选择模型和推理档位的应用范围".into();
                    self.picker.rows = vec![
                        Suggestion {
                            name: "仅应用到 Plan 模式".into(),
                            detail: "更新当前 Plan 模式并保存 Plan 档位".into(),
                            choice: Choice::ModelScope {
                                model: model.clone(),
                                effort: effort.clone(),
                                scope: ModelScope::Plan,
                            },
                        },
                        Suggestion {
                            name: "应用到所有模式和 Plan".into(),
                            detail: "更新当前会话、全局默认和 Plan 档位".into(),
                            choice: Choice::ModelScope {
                                model: model.clone(),
                                effort: effort.clone(),
                                scope: ModelScope::AllModesAndPlan,
                            },
                        },
                        Suggestion {
                            name: "仅当前会话".into(),
                            detail: "不更改全局默认".into(),
                            choice: Choice::ModelScope {
                                model,
                                effort,
                                scope: ModelScope::Session,
                            },
                        },
                    ];
                    self.picker.token = Some(Token {
                        kind: 's',
                        query: String::new(),
                        range: 0..0,
                    });
                } else if can_change_default {
                    self.picker.title = "选择模型和推理档位的应用范围".into();
                    self.picker.rows = vec![
                        Suggestion {
                            name: "默认模型和档位".into(),
                            detail: "应用到当前会话并更新全局默认".into(),
                            choice: Choice::ModelScope {
                                model: model.clone(),
                                effort: effort.clone(),
                                scope: ModelScope::Defaults,
                            },
                        },
                        Suggestion {
                            name: "仅当前会话".into(),
                            detail: "不更改全局默认".into(),
                            choice: Choice::ModelScope {
                                model,
                                effort,
                                scope: ModelScope::Session,
                            },
                        },
                    ];
                    self.picker.token = Some(Token {
                        kind: 's',
                        query: String::new(),
                        range: 0..0,
                    });
                } else {
                    self.apply_model_settings(model, effort, ModelScope::Session, cx);
                }
            }
            Choice::ModelMoreReasoning {
                model,
                efforts,
                current_effort,
                can_change_default,
            } => {
                self.picker.title = "More reasoning".into();
                self.picker.rows = efforts
                    .into_iter()
                    .map(|(effort, description)| Suggestion {
                        name: effort.clone(),
                        detail: if current_effort.as_deref() == Some(&effort) {
                            ["当前档位", description.as_str()]
                                .into_iter()
                                .filter(|value| !value.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ")
                        } else {
                            description
                        },
                        choice: Choice::ModelEffort {
                            model: model.clone(),
                            effort,
                            can_change_default,
                        },
                    })
                    .collect();
                self.picker.selected = 0;
            }
            Choice::ModelScope {
                model,
                effort,
                scope,
            } => {
                self.apply_model_settings(model, effort, scope, cx);
            }
            Choice::Settings(settings) => {
                if !self.can_update_thread_settings() {
                    return;
                }
                let owner = self.picker.owner.unwrap();
                let mut params = settings.clone();
                if let Some(mode) = params.get_mut("collaborationMode")
                    && let Some(mode) = mode.as_object_mut()
                {
                    let mut mode_settings = mode
                        .get("settings")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    if !mode_settings.contains_key("model")
                        && let Some(model) = self.chat().and_then(|chat| chat.model.clone())
                    {
                        mode_settings.insert("model".into(), json!(model));
                    }
                    if !mode_settings.contains_key("reasoning_effort")
                        && let Some(effort) = self.chat().and_then(|chat| chat.effort.clone())
                    {
                        mode_settings.insert("reasoning_effort".into(), json!(effort));
                    }
                    mode.insert("settings".into(), Value::Object(mode_settings));
                }
                if let Some(thread) = self.chat().and_then(|chat| chat.id.clone()) {
                    params["threadId"] = json!(thread);
                }
                self.request_composer_rpc(
                    owner,
                    "thread/settings/update",
                    params.clone(),
                    ServerAction::UpdateSettings { settings: params },
                    cx,
                );
            }
            Choice::Feature { name, enabled } => {
                let owner = self.picker.owner.unwrap();
                self.request_composer_rpc(
                    owner,
                    "experimentalFeature/enablement/set",
                    json!({"enablement":{name.clone():enabled}}),
                    ServerAction::FeatureSet { name, enabled },
                    cx,
                );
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
                self.replace_token(active, format!("{}{} ", "$", skill.name));
            }
            Choice::File(file) => match reference(Path::new(&file)) {
                Ok(value) => self.replace_token(active, format!("{value} ")),
                Err(error) => self.notice = error.to_string(),
            },
        }
    }
    fn can_update_thread_settings(&mut self) -> bool {
        if self
            .chat()
            .is_some_and(|chat| chat.id.is_some() && !chat.busy)
        {
            return true;
        }
        self.notice = "请等待会话空闲并已保存后再修改设置".into();
        false
    }
    fn apply_model_settings(
        &mut self,
        model: String,
        effort: String,
        scope: ModelScope,
        cx: &mut Context<Self>,
    ) {
        if !self.can_update_thread_settings() {
            return;
        }
        let owner = self.picker.owner.unwrap();
        let mut params = json!({"model":model,"effort":effort});
        if matches!(scope, ModelScope::Plan | ModelScope::AllModesAndPlan) {
            let mut collaboration_mode = self
                .chat()
                .and_then(|chat| chat.collaboration_mode.clone())
                .unwrap_or_else(|| json!({}));
            collaboration_mode["mode"] = json!("plan");
            collaboration_mode["settings"]["model"] = json!(model);
            collaboration_mode["settings"]["reasoning_effort"] = json!(effort);
            params["collaborationMode"] = collaboration_mode;
        }
        if let Some(thread) = self.chat().and_then(|chat| chat.id.clone()) {
            params["threadId"] = json!(thread);
        }
        self.request_composer_rpc(
            owner,
            "thread/settings/update",
            params.clone(),
            match scope {
                ModelScope::Session => ServerAction::UpdateSettings { settings: params },
                ModelScope::Defaults => ServerAction::ApplySessionThenDefaults {
                    settings: params,
                    model,
                    effort,
                    scope: DefaultScope::Models,
                },
                ModelScope::Plan => ServerAction::ApplySessionThenDefaults {
                    settings: params,
                    model,
                    effort,
                    scope: DefaultScope::Plan,
                },
                ModelScope::AllModesAndPlan => ServerAction::ApplySessionThenDefaults {
                    settings: params,
                    model,
                    effort,
                    scope: DefaultScope::AllModesAndPlan,
                },
            },
            cx,
        );
    }
    fn replace_token(&mut self, token: Token, mut replacement: String) {
        let Some(chat) = self.chat_mut() else { return };
        // Reuse the existing separator when editing a reference mid-sentence.
        let mut cursor = token.range.start + replacement.len();
        if replacement.ends_with(' ')
            && chat.draft[token.range.end..]
                .starts_with(|c: char| c.is_whitespace() || "，。！？；：、）】》".contains(c))
        {
            replacement.pop();
            if !chat.draft[token.range.end..].starts_with(' ') {
                cursor -= 1;
            }
        }
        chat.draft.replace_range(token.range, &replacement);
        self.select_input(cursor, cursor);
        self.picker = Picker::default();
    }
    fn run_slash(&mut self, command: &str, cx: &mut Context<Self>) {
        let Some(project) = self.project() else {
            return;
        };
        let Some(id) = project.selected else { return };
        let Some(chat) = project.chat() else { return };
        let project_root = project.session_root().clone();
        let thread_id = chat.id.clone();
        match command {
            "worktree" => {
                self.set_server_menu(id, "/worktree · 选择会话工作目录", Vec::new());
                self.picker.loading = true;
                let ticket = self.picker.revision.next();
                let cancelled = ticket.clone();
                let root = self.project().map(|project| project.root.clone());
                let task = cx.background_spawn(async move {
                    let Some(root) = root else {
                        return Err("请先选择项目".to_owned());
                    };
                    let paths =
                        workbench_core::git::worktrees(&root).map_err(|error| error.to_string())?;
                    let mut choices = Vec::with_capacity(paths.len() + 1);
                    choices.push((root.clone(), "项目主目录".to_owned()));
                    for path in paths {
                        if cancelled.load(Ordering::Acquire) {
                            break;
                        }
                        if path == root {
                            continue;
                        }
                        let branch =
                            workbench_core::branch(&path, &|| cancelled.load(Ordering::Acquire))
                                .unwrap_or_else(|_| "工作树".into());
                        choices.push((path, branch));
                    }
                    Ok::<_, String>(choices)
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |app, cx| {
                        if !app.composer_active()
                            || app.picker.owner != Some(id)
                            || !app.picker.revision.accepts(&ticket)
                        {
                            return;
                        }
                        app.picker.loading = false;
                        match result {
                            Ok(choices) => {
                                let current = app
                                    .project()
                                    .and_then(|project| project.slot(id))
                                    .and_then(|slot| slot.execution_root.clone());
                                for (path, branch) in choices {
                                    let selected =
                                        current.as_ref().is_some_and(|active| active == &path)
                                            || current.is_none()
                                                && app
                                                    .project()
                                                    .is_some_and(|project| project.root == path);
                                    let name = if branch == "项目主目录" {
                                        branch
                                    } else {
                                        format!(
                                            "{branch}  ·  {}",
                                            path.file_name()
                                                .and_then(|name| name.to_str())
                                                .unwrap_or("工作树")
                                        )
                                    };
                                    app.picker.rows.push(Suggestion {
                                        name: format!(
                                            "{}{}",
                                            if selected { "✓  " } else { "    " },
                                            name
                                        ),
                                        detail: path.display().to_string(),
                                        choice: Choice::Worktree(path),
                                    });
                                }
                                if app.picker.rows.is_empty() {
                                    app.picker.problem = "当前项目没有可用的 Git 工作树".into();
                                }
                            }
                            Err(error) => app.picker.problem = error,
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            "model" => {
                self.set_server_menu(id, "/model", Vec::new());
                self.request_composer_rpc(
                    id,
                    "modelProvider/list",
                    json!({}),
                    ServerAction::ModelProviders,
                    cx,
                );
            }
            "permissions" => {
                self.set_server_menu(id, "/permissions", Vec::new());
                self.request_composer_rpc(
                    id,
                    "permissionProfile/list",
                    json!({"cwd":project_root,"limit":100}),
                    ServerAction::Permissions,
                    cx,
                );
            }
            "plan" => {
                self.set_server_menu(id, "/plan", Vec::new());
                self.request_composer_rpc(
                    id,
                    "collaborationMode/list",
                    json!({}),
                    ServerAction::Plan,
                    cx,
                );
            }
            "experimental" => {
                let mut params = json!({"limit":100});
                if let Some(thread) = thread_id.as_ref() {
                    params["threadId"] = json!(thread);
                }
                self.set_server_menu(id, "/experimental", Vec::new());
                self.request_composer_rpc(
                    id,
                    "experimentalFeature/list",
                    params,
                    ServerAction::Experimental,
                    cx,
                );
            }
            "new" | "clear" => self.act(Action::NewChat, cx),
            "quit" | "exit" => self.act(Action::CloseTab, cx),
            "archive" => self.act(Action::ArchiveSlot(id), cx),
            "diff" => self.act(Action::Changes, cx),
            "usage" => self.act(Action::Panel(Panel::Usage), cx),
            "rename" => self.rename_session(),
            "config" | "agents" | "theme" | "plugins" => {
                self.settings_section = match command {
                    "agents" => SettingsSection::Agents,
                    "plugins" => SettingsSection::Plugins,
                    "config" => SettingsSection::Workspace,
                    _ => SettingsSection::Appearance,
                };
                self.show_settings(cx);
            }
            "mention" | "skills" => {
                self.append_composer_hint(if command == "mention" { "@" } else { "$" }, cx)
            }
            "resume" => {
                self.picker = Picker {
                    owner: Some(id),
                    token: Some(Token {
                        kind: 'r',
                        query: String::new(),
                        range: 0..0,
                    }),
                    ..Default::default()
                };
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
            _ => self.notice = format!("/{command} 尚无对应的工作台操作"),
        }
    }
    pub(super) fn submit_composer(&mut self, queue: bool, cx: &mut Context<Self>) {
        if self.field == Field::Composer && !self.marked.is_empty() {
            return;
        }
        let slash_command = self.project().and_then(|project| {
            let text = project
                .active()
                .and_then(|slot| match &slot.kind {
                    Kind::Chat(chat) if chat.images.is_empty() => Some(chat.draft.as_str()),
                    _ => None,
                })
                .or_else(|| (!project.draft.is_empty()).then_some(project.draft.as_str()))?;
            let value = text.trim();
            let body = value.strip_prefix('/')?;
            let name = body.split_whitespace().next()?.to_ascii_lowercase();
            COMMANDS
                .iter()
                .find_map(|(known, _)| (*known == name).then_some((*known, value.to_owned())))
        });
        if let Some((name, _raw)) = slash_command {
            if let Some(project) = self.project_mut() {
                if let Some(chat) = project.chat_mut() {
                    chat.clear_draft();
                } else {
                    project.draft.clear();
                }
            }
            self.selection = 0..0;
            self.picker = Picker::default();
            self.run_slash(name, cx);
            return;
        }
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
    fn existing_app_server_thread_keeps_its_working_directory() {
        let project = Path::new("/project");
        let worktree = Path::new("/worktrees/feature");
        assert_eq!(
            worktree_switch_block_reason(false, false, project, worktree),
            None
        );
        assert_eq!(
            worktree_switch_block_reason(false, true, project, project),
            None
        );
        assert_eq!(
            worktree_switch_block_reason(false, true, project, worktree),
            Some("已启动会话的工作目录固定，请新建会话后再切换工作树")
        );
        assert_eq!(
            worktree_switch_block_reason(true, false, project, worktree),
            Some("当前会话正在运行，请在本轮结束后切换工作目录")
        );
    }
    #[test]
    fn token_boundaries() {
        for value in [
            "你好 $review",
            "提及 @src/app",
            "查看@说明",
            "参考@\"文档 副本\"",
            "/diff",
        ] {
            assert!(token(value, value.len()..value.len()).is_some())
        }
        let multiline = "/review\n/diff";
        let second_command = token(multiline, multiline.len()..multiline.len()).unwrap();
        assert_eq!(second_command.kind, '/');
        assert_eq!(second_command.query, "diff");
        for value in ["a@b", "x$y", "/new arg", "汉 /diff"] {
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
        let quoted = "引用 @\"folder with spaces/read me.md\"";
        let quoted_token = token(quoted, quoted.len()..quoted.len()).unwrap();
        assert_eq!(quoted_token.query, "folder with spaces/read me.md");
        assert_eq!(
            &quoted[quoted_token.range],
            "@\"folder with spaces/read me.md\""
        );
        assert_eq!(
            reference(Path::new("a b/c\"d\\e")).unwrap(),
            "@\"a b/c\\\"d\\\\e\""
        );
        assert!(reference(Path::new("a\nb")).is_err());
    }

    #[test]
    fn editing_a_reference_replaces_only_its_own_path() {
        let value = r#"前 @"a b/c\"d\\e" 后"#;
        let caret = r#"前 @"a b/c\"d"#.len();
        let found = token(value, caret..caret).unwrap();
        assert_eq!(found.query, "a b/c\"d");
        assert_eq!(&value[found.range], r#"@"a b/c\"d\\e""#);
        let open = "前 @\"path with spaces";
        assert_eq!(
            token(open, open.len()..open.len()).unwrap().query,
            "path with spaces"
        );
        let value = "前\n/st\n后";
        let caret = "前\n/st".len();
        assert_eq!(&value[token(value, caret..caret).unwrap().range], "/st");
        for value in [
            "@\"ok\" 后",
            "前\n/diff arg",
            "a@b.com",
            "https://a/b",
            "@\"x\nabc",
        ] {
            assert!(token(value, value.len()..value.len()).is_none(), "{value}");
        }
    }

    #[test]
    fn commands_allow_indent_and_file_edits_preserve_chinese_punctuation() {
        let draft = "说明\n  /sta  \n继续";
        let at = "说明\n  /sta".len();
        let t = token(draft, at..at).unwrap();
        assert_eq!(&draft[t.range], "/sta");
        for draft in ["看 @src/a.rs，然后", "【@项目/资料.md】"] {
            let at = draft.find(['，', '】']).unwrap();
            let t = token(draft, at..at).unwrap();
            assert_eq!(t.range.end, at);
            assert!(token(draft, draft.len()..draft.len()).is_none());
        }
        assert_eq!(
            reference(Path::new("测试，副本.txt")).unwrap(),
            "@\"测试，副本.txt\""
        );
    }
    #[test]
    fn a_draft_over_64_mib_can_be_queued_without_truncation() {
        let mut chat = Chat::default();
        chat.draft = "x".repeat(64 * 1024 * 1024);
        chat.draft.push_str("末尾");
        chat.enqueue().unwrap();
        assert!(chat.draft.is_empty());
        assert!(chat.queued[0].text.ends_with("末尾"));
        assert_eq!(chat.queued[0].text.len(), 64 * 1024 * 1024 + 6);
    }
}

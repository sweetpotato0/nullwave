//! A completion or output chunk can arrive after another item. The identity
//! is the pair (turn, item), including when replaying a read-only snapshot.
use super::super::syntax;
use super::*;
use std::path::Path;
pub(in crate::app) const GROUPED_PREVIEW_LIMIT: usize = 1024 * 1024;
pub(in crate::app) const GROUPED_COPY_LIMIT: usize = 128 * 1024;

pub(in crate::app) fn grouped_preview_text(operations: &[&Operation], limit: usize) -> String {
    let mut text = String::new();
    let mut remaining = limit;
    let mut truncated = false;
    for operation in operations {
        for part in [&operation.input, &operation.detail] {
            if part.is_empty() {
                continue;
            }
            if !text.is_empty() {
                if remaining == 0 {
                    truncated = true;
                    break;
                }
                text.push('\n');
                remaining -= 1;
            }
            let end = part.floor_char_boundary(remaining);
            text.push_str(&part[..end]);
            remaining -= end;
            if end < part.len() {
                truncated = true;
                break;
            }
        }
        if truncated {
            break;
        }
    }
    if truncated {
        text.push_str("\n…");
    }
    text
}
use workbench_core::work_summary::{Kind, Work, agent_active};

fn clipped(text: &str, n: usize) -> String {
    if text.len() <= n {
        text.to_owned()
    } else if n < 3 {
        String::new()
    } else {
        format!("{}…", &text[..text.floor_char_boundary(n - 3)])
    }
}
fn tail(text: &str, n: usize) -> String {
    if text.len() <= n {
        return text.to_owned();
    }
    if n < 4 {
        return String::new();
    }
    format!(
        "…\n{}",
        &text[text.ceil_char_boundary(text.len() - n + 4)..]
    )
}
fn symbol(kind: Kind) -> &'static str {
    match kind {
        Kind::Tool => "wrench.and.screwdriver",
        Kind::Read => "book.closed",
        Kind::Search => "magnifyingglass",
        Kind::List => "folder",
        Kind::Run => "terminal",
        Kind::Added => "doc.badge.plus",
        Kind::Deleted => "trash",
        Kind::Renamed => "arrow.left.arrow.right",
        Kind::Modified | Kind::Mixed => "pencil.line",
        Kind::Image => "photo",
        Kind::Web => "globe",
        Kind::Agent => "person.2",
        Kind::Compact => "rectangle.compress.vertical",
    }
}
fn summary(kind: Kind, n: usize) -> String {
    match kind {
        Kind::Tool => format!("已加载 {n} 个工具"),
        Kind::Read => format!("已读取 {n} 个文件"),
        Kind::Search => format!("已搜索文件 {n} 次"),
        Kind::List if n == 1 => "已列出文件".into(),
        Kind::List => format!("已列出文件 {n} 次"),
        Kind::Run => format!("执行了 {n} 条命令"),
        Kind::Image => format!("已查看 {n} 张图像"),
        Kind::Web => format!("已搜索网页 {n} 次"),
        Kind::Agent => format!("调用了 {n} 个子代理"),
        Kind::Compact => format!("压缩上下文 {n} 次"),
        _ => format!("{}了 {n} 个文件", verb(kind)),
    }
}
fn verb(kind: Kind) -> &'static str {
    match kind {
        Kind::Added => "新增",
        Kind::Deleted => "删除",
        Kind::Renamed => "重命名",
        Kind::Modified => "修改",
        _ => "变更",
    }
}
fn change_kind(change: &Value, diff: &str) -> Kind {
    let kind = &change["kind"];
    match kind["type"]
        .as_str()
        .or(kind.as_str())
        .or(change["changeType"].as_str())
    {
        Some("add" | "added" | "create") => Kind::Added,
        Some("delete" | "deleted" | "remove") => Kind::Deleted,
        Some("rename" | "renamed" | "move") => Kind::Renamed,
        _ if kind["move_path"].as_str().is_some_and(|s| !s.is_empty()) => Kind::Renamed,
        None if diff.contains("new file mode ") => Kind::Added,
        None if diff.contains("deleted file mode ") => Kind::Deleted,
        _ => Kind::Modified,
    }
}
fn display_command<'a>(raw: &'a str, parsed: Option<&'a str>) -> &'a str {
    let mut fields = raw.splitn(3, char::is_whitespace);
    let shell = fields.next().unwrap_or_default().rsplit('/').next();
    if !matches!(shell, Some("sh" | "zsh" | "bash" | "fish" | "dash" | "ksh"))
        || !matches!(fields.next(), Some("-lc" | "-c" | "-ilc"))
    {
        return if raw.is_empty() {
            parsed.unwrap_or("")
        } else {
            raw
        };
    }
    if let Some(text) = parsed.filter(|t| !t.is_empty()) {
        return text;
    }
    let payload = fields.next().unwrap_or_default();
    if let Some(q @ ('\'' | '"')) = payload.chars().next()
        && let Some(inner) = payload[1..].strip_suffix(q)
        && !inner.contains(q)
    {
        return inner;
    }
    raw
}

// Explicit creates and deletes contain file contents, updates carry a patch.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) struct ChangeLines {
    pub added: usize,
    pub removed: usize,
}
impl ChangeLines {
    fn parse(kind: Kind, explicit: bool, diff: &str) -> Self {
        if explicit && matches!(kind, Kind::Added | Kind::Deleted) {
            let n = diff.lines().count();
            return if kind == Kind::Added {
                Self {
                    added: n,
                    removed: 0,
                }
            } else {
                Self {
                    added: 0,
                    removed: n,
                }
            };
        }
        let counts = workbench_core::git::diff_counts(diff.as_bytes());
        if counts.hunks > 0 {
            return Self {
                added: counts.added,
                removed: counts.removed,
            };
        }
        // Some patchUpdated notifications have no hunk header.
        let mut result = Self::default();
        for line in diff.lines() {
            if line.starts_with('+') && !line.starts_with("+++ ") {
                result.added += 1;
            }
            if line.starts_with('-') && !line.starts_with("--- ") {
                result.removed += 1;
            }
        }
        result
    }
    fn merge(&mut self, other: Self) {
        self.added += other.added;
        self.removed += other.removed;
    }
}

fn headline(text: &str) -> String {
    clipped(
        text.split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
            .next()
            .unwrap_or_default()
            .trim(),
        512,
    )
}

pub(in crate::app) struct Operation {
    files: Vec<(String, ChangeLines)>,
    id: String,
    pub(super) turn: String,
    actions: Vec<(Kind, String)>,
    phrase: String,
    commands: Vec<(Kind, String)>,
    pub images: Vec<Arc<str>>,
    pub command: bool,
    pub change: bool,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<u64>,
    pub syntax: Vec<syntax::Span>,
    pub input: String,
    pub title: String,
    pub detail: String,
    pub running: bool,
    pub failed: bool,
    pub interrupted: bool,
    pub declined: bool,
    lifecycle: bool,
    pub hidden: bool,
}

/// A follow snapshot or eviction may change both row and item offsets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct ActivityPreview {
    owner: (Uuid, Uuid),
    turn: String,
    items: Vec<String>,
    pub summary: Option<String>,
}

impl ActivityPreview {
    pub fn resolve<'a>(&self, owner: (Uuid, Uuid), chat: &'a Chat) -> Option<&'a Operation> {
        self.resolve_all(owner, chat)?.into_iter().next()
    }

    pub fn resolve_all<'a>(
        &self,
        owner: (Uuid, Uuid),
        chat: &'a Chat,
    ) -> Option<Vec<&'a Operation>> {
        if self.owner != owner || self.items.is_empty() || self.items.len() > 128 {
            return None;
        }
        self.items
            .iter()
            .map(|item| {
                let (i, j) = chat.operation_location(&self.turn, item)?;
                let operation = &chat.work[&i].items[j];
                (!operation.hidden).then_some(operation)
            })
            .collect()
    }
}

#[derive(Clone)]
pub(in crate::app) struct DetailLabel {
    pub operation: usize,
    pub label: usize,
    pub icon: &'static str,
    pub title: String,
    pub operations: Vec<usize>,
}
impl Operation {
    pub fn preview(&self, owner: (Uuid, Uuid)) -> ActivityPreview {
        ActivityPreview {
            owner,
            turn: self.turn.clone(),
            items: vec![self.id.clone()],
            summary: None,
        }
    }

    pub fn preview_many(
        owner: (Uuid, Uuid),
        operations: &[&Operation],
        summary: String,
    ) -> ActivityPreview {
        ActivityPreview {
            owner,
            turn: operations
                .first()
                .map_or_else(String::new, |op| op.turn.clone()),
            items: operations
                .iter()
                .take(128)
                .map(|op| op.id.clone())
                .collect(),
            summary: Some(summary),
        }
    }

    pub fn labels(&self) -> Vec<(&'static str, String)> {
        if !self.files.is_empty() {
            let mut title = self.label();
            for (path, lines) in &self.files {
                title.push_str(" · ");
                title.push_str(&headline(path.rsplit('/').next().unwrap_or(path)));
                if lines.added > 0 {
                    title.push_str(&format!(" +{}", lines.added));
                }
                if lines.removed > 0 {
                    title.push_str(&format!(
                        "{}−{}",
                        if lines.added > 0 { ", " } else { " " },
                        lines.removed
                    ));
                }
            }
            return vec![(self.symbol(), clipped(&title, 16 * 1024))];
        }
        if self.commands.is_empty() {
            return vec![(self.symbol(), self.label())];
        }
        // Like the CLI, only coalesce reads when the whole command is reads.
        // A mixed command keeps the server's action order, including repeats.
        let mut rows = if self.reads_only() {
            let mut seen = std::collections::HashSet::new();
            let names = self
                .actions
                .iter()
                .filter(|(_, name)| seen.insert(name))
                .map(|(_, name)| headline(name))
                .collect::<Vec<_>>();
            vec![(
                "book",
                format!("{}读取 {}", self.command_prefix(), names.join(", ")),
            )]
        } else {
            self.commands
                .iter()
                .map(|(kind, phrase)| {
                    let icon = if *kind == Kind::Read {
                        "book"
                    } else {
                        symbol(*kind)
                    };
                    (
                        icon,
                        format!("{}{}", self.command_prefix(), headline(phrase)),
                    )
                })
                .collect()
        };
        // The exit code belongs to the shell invocation, not each subcommand.
        if let Some(code) = self.exit_code.filter(|&code| code != 0)
            && !self.declined
            && !self.interrupted
            && let Some((_, last)) = rows.last_mut()
        {
            last.push_str(&format!("（命令退出码 {code}）"));
        }
        rows
    }
    fn reads_only(&self) -> bool {
        !self.commands.is_empty() && self.commands.iter().all(|(kind, _)| *kind == Kind::Read)
    }
    fn can_coalesce_reads(&self) -> bool {
        !self.hidden
            && self.images.is_empty()
            && self.reads_only()
            && !self.failed
            && !self.interrupted
            && !self.declined
    }
    pub(super) fn status_header(&self) -> String {
        if self.command {
            return if self.reads_only() {
                let mut seen = std::collections::HashSet::new();
                let files = self
                    .actions
                    .iter()
                    .filter(|(kind, name)| *kind == Kind::Read && seen.insert(name.as_str()))
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>();
                format!("Reading {}", files.join(", "))
            } else {
                "Running command".into()
            };
        }
        let (kind, target) = self
            .actions
            .last()
            .map_or((Kind::Tool, ""), |(kind, target)| (*kind, target.as_str()));
        match kind {
            Kind::Read => format!("Reading {target}"),
            Kind::Search => format!(
                "Searching {}",
                self.phrase.strip_prefix("搜索").unwrap_or("files")
            ),
            Kind::List => format!(
                "Listing {}",
                self.phrase.strip_prefix("浏览 ").unwrap_or("files")
            ),
            Kind::Added | Kind::Deleted | Kind::Renamed | Kind::Modified | Kind::Mixed => {
                "Editing files".into()
            }
            Kind::Run => "Running command".into(),
            Kind::Web => self.phrase.replacen("搜索网页", "Searching the web", 1),
            Kind::Agent => "Calling subagent".into(),
            Kind::Compact => "Compacting context".into(),
            Kind::Image => {
                if self.phrase == "生成图像" {
                    "Generating image".into()
                } else {
                    "Viewing image".into()
                }
            }
            Kind::Tool => format!("Calling {target}"),
        }
    }
    fn command_prefix(&self) -> &'static str {
        if self.failed && !self.declined && self.exit_code.is_some_and(|code| code != 0) {
            ""
        } else {
            self.status_prefix()
        }
    }
    pub fn change_lines(&self, index: usize) -> Option<ChangeLines> {
        self.files.get(index).map(|(_, lines)| *lines)
    }
    pub fn file_changes(&self) -> &[(String, ChangeLines)] {
        &self.files
    }
    pub fn subtitle(&self) -> &'static str {
        if self.command {
            "命令与输出"
        } else if self.change {
            "文件变更详情"
        } else {
            "参数与输出"
        }
    }
    pub fn symbol(&self) -> &'static str {
        symbol(self.actions.last().map_or(Kind::Run, |a| a.0))
    }
    pub fn label(&self) -> String {
        format!("{}{}", self.status_prefix(), headline(&self.phrase))
    }
    fn status_prefix(&self) -> &'static str {
        if self.declined {
            "已拒绝 · "
        } else if self.interrupted {
            "已中断 · "
        } else if self.failed {
            "失败 · "
        } else if self.running {
            "正在"
        } else {
            "已"
        }
    }
    pub(in crate::app) fn parse(item: &Value, turn: &str, started: bool) -> Option<Self> {
        let id = item["id"].as_str().unwrap_or_default();
        if (started && id.is_empty()) || id.len() > 256 || turn.len() > 256 {
            return None;
        }
        let ty = item["type"].as_str()?;
        let lifecycle = ty == "subAgentActivity";
        let status = item[if lifecycle { "kind" } else { "status" }]
            .as_str()
            .unwrap_or_default();
        let mut running = matches!(status, "inProgress" | "started" | "interacted")
            || (status.is_empty() && started);
        let mut images = Vec::new();
        let parts = match ty {
            "functionCallOutput" | "function_call_output" => item["output"].as_array(),
            "dynamicToolCall" => item["contentItems"].as_array(),
            "mcpToolCall" => item["result"]["content"].as_array(),
            _ => None,
        };
        let mut available = 64 * 1024 * 1024;
        for part in parts.into_iter().flatten().take(128) {
            if images.len() == 8 {
                break;
            }
            if !matches!(
                part["type"].as_str(),
                Some("image" | "input_image" | "inputImage" | "localImage" | "output_image")
            ) {
                continue;
            }
            let src = part["path"]
                .as_str()
                .or(part["localPath"].as_str())
                .or(part["uri"].as_str())
                .or(part["url"].as_str())
                .or(part["imageUrl"].as_str())
                .or(part["image_url"].as_str());
            if let Some(url) = src.filter(|s| {
                !s.is_empty()
                    && s.len() <= available
                    && (s.len() <= 8192 || s.starts_with("data:image/"))
            }) {
                available -= url.len();
                images.push(Arc::from(url));
            } else if let (Some(mime), Some(data)) =
                (part["mimeType"].as_str(), part["data"].as_str())
                && mime.starts_with("image/")
                && mime.len() <= 64
                && data.len() <= available
            {
                available -= data.len();
                images.push(Arc::from(format!("data:{mime};base64,{data}")));
            }
        }
        let mut files = Vec::<(String, ChangeLines)>::new();
        let mut actions = Vec::new();
        let mut commands = Vec::new();
        let mut input = String::new();
        let mut detail = String::new();
        let mut syntax_spans = Vec::new();
        let mut syntax_budget = syntax::MAX_DIFF_INPUT;
        let mut phrase = String::new();
        let title = match ty {
            "commandExecution" | "command_execution" => {
                let parsed = item["commandActions"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let command = display_command(
                    item["command"].as_str().unwrap_or_default(),
                    parsed
                        .first()
                        .filter(|_| parsed.len() == 1)
                        .and_then(|a| a["command"].as_str()),
                );
                let display = clipped(command, 1024);
                for action in parsed.iter().take(128) {
                    let path = action["path"]
                        .as_str()
                        .or(action["name"].as_str())
                        .unwrap_or("");
                    let name = clipped(
                        path.trim_end_matches('/').rsplit('/').next().unwrap_or(""),
                        256,
                    );
                    let mut key = String::new();
                    let kind = match action["type"].as_str() {
                        Some("read") => {
                            key = if name.is_empty() {
                                "文件".into()
                            } else {
                                name
                            };
                            phrase = format!("读取 {key}");
                            Kind::Read
                        }
                        Some("search") => {
                            let query = clipped(action["query"].as_str().unwrap_or(""), 256);
                            phrase = match (name.is_empty(), query.is_empty()) {
                                (true, true) => "搜索".into(),
                                (true, false) => format!("搜索“{query}”"),
                                (false, true) => format!("搜索 {name}"),
                                _ => format!("搜索 {name} 中的“{query}”"),
                            };
                            Kind::Search
                        }
                        Some("listFiles") => {
                            phrase =
                                format!("浏览 {}", if name.is_empty() { "目录" } else { &name });
                            Kind::List
                        }
                        _ => {
                            phrase = format!(
                                "运行 {}",
                                headline(action["command"].as_str().unwrap_or(&display))
                            );
                            Kind::Run
                        }
                    };
                    commands.push((kind, phrase.clone()));
                    actions.push((kind, key));
                }
                if actions.is_empty() {
                    phrase = format!("运行 {}", display.lines().next().unwrap_or("命令"));
                }
                input = command.to_owned();
                detail = item["aggregatedOutput"].as_str().unwrap_or("").to_owned();
                display
            }
            "fileChange" | "file_change" => {
                let mut combined = None;
                let mut names = std::collections::HashMap::new();
                for change in item["changes"].as_array().into_iter().flatten().take(512) {
                    let k = &change["kind"];
                    let Some(path) = change["path"]
                        .as_str()
                        .or(k["path"].as_str())
                        .or(k["move_path"].as_str())
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let diff = change["diff"].as_str().or(k["diff"].as_str()).unwrap_or("");
                    let kind = change_kind(change, diff);
                    let i = *names.entry(path).or_insert_with(|| {
                        files.push((path.to_owned(), ChangeLines::default()));
                        files.len() - 1
                    });
                    let explicit =
                        k.is_string() || k["type"].is_string() || change["changeType"].is_string();
                    files[i].1.merge(ChangeLines::parse(kind, explicit, diff));
                    actions.push((kind, path.to_owned()));
                    combined = Some(if combined.is_some_and(|old| old != kind) {
                        Kind::Mixed
                    } else {
                        kind
                    });
                    detail.push_str(&format!("{} {path}\n", verb(kind)));
                    // App-server updates replay the whole growing patch many
                    // times while an edit is running. Highlight once the
                    // operation is settled, so transcript replay stays cheap.
                    if !running && diff.len() <= syntax_budget {
                        syntax_spans.extend(syntax::diff_source(
                            Path::new(path),
                            diff,
                            detail.len(),
                            &|| false,
                        ));
                        syntax_budget -= diff.len();
                    }
                    detail.push_str(diff);
                    detail.push('\n');
                }
                let verb = verb(combined.unwrap_or(Kind::Modified));
                phrase = if names.is_empty() {
                    format!("{verb}文件")
                } else {
                    format!("{verb} {} 个文件", names.len())
                };
                phrase.clone()
            }
            "webSearch" => {
                actions.push((Kind::Web, String::new()));
                let query = clipped(item["query"].as_str().unwrap_or(""), 512);
                phrase = if query.is_empty() {
                    "搜索网页".into()
                } else {
                    format!("搜索网页“{query}”")
                };
                query
            }
            "mcpToolCall" | "dynamicToolCall" => {
                let name = [
                    item["server"].as_str().or(item["namespace"].as_str()),
                    item["tool"].as_str(),
                ]
                .into_iter()
                .flatten()
                .map(|s| clipped(s, 256))
                .collect::<Vec<_>>()
                .join(" / ");
                let name = if name.is_empty() {
                    "工具调用".into()
                } else {
                    name
                };
                actions.push((Kind::Tool, name.clone()));
                phrase = item["arguments"]["title"]
                    .as_str()
                    .map(|s| clipped(s, 320))
                    .unwrap_or_else(|| format!("调用 {name}"));
                if let Some(args) = item.get("arguments").filter(|args| !args.is_null()) {
                    input = match args.as_str() {
                        Some(s) => s.to_owned(),
                        None => serde_json::to_string_pretty(args).unwrap_or_default(),
                    };
                }
                let parts = item["result"]["content"]
                    .as_array()
                    .or(item["contentItems"].as_array());
                for text in parts
                    .into_iter()
                    .flatten()
                    .take(128)
                    .filter_map(|p| p["text"].as_str())
                    .chain(item["error"]["message"].as_str())
                {
                    if !detail.is_empty() {
                        detail.push('\n')
                    }
                    detail.push_str(text);
                }
                name
            }
            "collabAgentToolCall" | "subAgentActivity" => {
                let states = item["agentsStates"].as_object();
                if running && let Some(states) = states.filter(|s| !s.is_empty()) {
                    running = states
                        .values()
                        .any(|s| agent_active(s["status"].as_str().unwrap_or("").as_bytes()));
                }
                for target in item["agentThreadId"]
                    .as_str()
                    .into_iter()
                    .chain(
                        item["receiverThreadIds"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .chain(
                        states
                            .into_iter()
                            .flat_map(|m| m.keys().map(String::as_str)),
                    )
                    .filter(|s| !s.is_empty() && s.len() <= 256)
                    .take(128)
                {
                    actions.push((Kind::Agent, target.into()));
                }
                if actions.is_empty() {
                    actions.push((Kind::Agent, String::new()));
                }
                phrase = "调用子代理".into();
                detail = tail(item["prompt"].as_str().unwrap_or_default(), 8192);
                clipped(item["tool"].as_str().unwrap_or("子代理"), 512)
            }
            "contextCompaction" => {
                actions.push((Kind::Compact, String::new()));
                phrase = item["title"]
                    .as_str()
                    .or(item["message"].as_str())
                    .filter(|text| !text.trim().is_empty())
                    .map(|text| clipped(text, 512))
                    .unwrap_or_else(|| "压缩会话上下文".into());
                phrase.clone()
            }
            "imageView"
            | "image_view"
            | "imageGeneration"
            | "functionCallOutput"
            | "function_call_output" => {
                // savedPath can belong to a previous machine or a cleaned-up cache.
                if ty == "imageGeneration"
                    && let Some(data) = item["result"]
                        .as_str()
                        .filter(|s| !s.is_empty() && s.len() <= available)
                {
                    images.push(if data.starts_with("data:") {
                        Arc::from(data)
                    } else {
                        Arc::from(format!("data:image/png;base64,{data}"))
                    });
                } else if let Some(path) = item["path"]
                    .as_str()
                    .or(item["savedPath"].as_str())
                    .or(item["url"].as_str())
                    .or(item["imageUrl"].as_str())
                    .or(item["image_url"].as_str())
                    .filter(|s| {
                        !s.is_empty()
                            && (s.len() <= 8192
                                || (s.starts_with("data:image/") && s.len() <= available))
                    })
                {
                    images.push(Arc::from(path));
                }
                if images.is_empty() && !matches!(ty, "imageView" | "image_view") {
                    return None;
                }
                for _ in 0..images.len().max(1) {
                    actions.push((Kind::Image, String::new()));
                }
                phrase = if ty == "imageGeneration" {
                    "生成图像"
                } else {
                    "查看图像"
                }
                .into();
                phrase.clone()
            }
            _ => return None,
        };
        let exit_code = item["exitCode"].as_i64();
        let successful_search_exit =
            exit_code == Some(1) && commands.iter().any(|(kind, _)| *kind == Kind::Search);
        let failed = matches!(status, "failed" | "declined")
            || item["success"] == false
            || exit_code.is_some_and(|n| n != 0) && !successful_search_exit;
        Some(Self {
            id: if id.is_empty() {
                Uuid::new_v4().to_string()
            } else {
                id.to_owned()
            },
            turn: turn.to_owned(),
            commands,
            files,
            images,
            command: matches!(ty, "commandExecution" | "command_execution"),
            change: matches!(ty, "fileChange" | "file_change"),
            exit_code,
            duration_ms: item["durationMs"].as_u64(),
            syntax: syntax_spans,
            input,
            actions,
            title,
            detail,
            phrase,
            running,
            lifecycle,
            failed,
            declined: status == "declined",
            interrupted: status == "interrupted",
            hidden: false,
        })
    }
    pub(super) fn patch(p: &Value) -> Option<Self> {
        let mut op = Self::parse(
            &json!({"type":"fileChange","id":p["itemId"],"changes":p["changes"]}),
            p["turnId"].as_str()?,
            true,
        )?;
        op.running = true;
        Some(op)
    }
}

#[derive(Default)]
pub(in crate::app) struct WorkGroup {
    pub items: Vec<Operation>,
    pub segments: Vec<(&'static str, String)>,
    pub failed: bool,
    pub running: bool,
}
impl WorkGroup {
    pub fn detail_rows(&self) -> Vec<DetailLabel> {
        collect_detail_rows(&self.items)
    }
    fn can_append(&self, op: &Operation) -> bool {
        !op.declined
            && self
                .items
                .last()
                .is_some_and(|last| !last.declined && last.turn == op.turn)
    }

    fn refresh(&mut self) -> String {
        let mut counts = Work::default();
        let mut seen = std::collections::HashSet::new();
        let mut active = None;
        let mut interrupted = false;
        self.failed = false;
        for op in self.items.iter_mut().rev() {
            op.hidden = op.lifecycle
                && op
                    .actions
                    .first()
                    .is_some_and(|(_, id)| !id.is_empty() && !seen.insert(id.as_str()));
            if op.hidden {
                continue;
            }
            if op.running && active.is_none() {
                active = Some((op.symbol(), op.label()));
            }
            self.failed |= op.failed;
            interrupted |= op.interrupted;
            if op.change && op.actions.is_empty() {
                continue;
            }
            if op.actions.is_empty() {
                counts.add(Kind::Run, b"", 1);
            }
            for (kind, key) in &op.actions {
                counts.add(*kind, key.as_bytes(), 1);
            }
        }
        self.running = active.is_some();
        self.segments.clear();
        if let Some(active) = active {
            self.segments.push(active);
        } else {
            let totals = counts.summary();
            for kind in Kind::ALL {
                let n = totals.count(kind);
                if n > 0 {
                    self.segments.push((symbol(kind), summary(kind, n)))
                }
            }
            if self.segments.is_empty() {
                self.segments.push(if interrupted {
                    ("stop.circle", "操作已中断".into())
                } else if self.failed {
                    ("exclamationmark.circle", "操作失败".into())
                } else {
                    ("list.bullet", format!("执行了 {} 项操作", self.items.len()))
                });
            }
        }
        self.segments
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    fn identity(&self) -> Option<(&str, &str)> {
        let first = self.items.first()?;
        (!first.id.is_empty() && !first.turn.is_empty()).then_some((&first.turn, &first.id))
    }
}

pub(in crate::app) fn grouped_field(
    operations: &[&Operation],
    output: bool,
    limit: usize,
) -> String {
    let mut text = String::new();
    let mut remaining = limit;
    for operation in operations {
        let part = if output {
            &operation.detail
        } else {
            &operation.input
        };
        if part.is_empty() {
            continue;
        }
        if !text.is_empty() {
            if remaining == 0 {
                text.push_str("\n…");
                break;
            }
            text.push('\n');
            remaining -= 1;
        }
        let end = part.floor_char_boundary(remaining);
        text.push_str(&part[..end]);
        remaining -= end;
        if end < part.len() {
            text.push_str("\n…");
            break;
        }
    }
    text
}

fn collect_detail_rows(items: &[Operation]) -> Vec<DetailLabel> {
    let mut rows = Vec::new();
    let mut index = 0;
    while index < items.len() {
        let op = &items[index];
        if op.hidden || (op.symbol() == "photo" && !op.images.is_empty()) {
            index += 1;
            continue;
        }
        if op.can_coalesce_reads() {
            let start = index;
            let mut names = std::collections::HashSet::new();
            let mut ordered = Vec::new();
            while let Some(next) = items.get(index)
                && next.can_coalesce_reads()
            {
                for (kind, name) in &next.actions {
                    if *kind == Kind::Read && names.insert(name.as_str()) {
                        ordered.push(headline(name));
                    }
                }
                index += 1;
            }
            rows.push(DetailLabel {
                operation: start,
                label: 0,
                icon: "book",
                title: format!(
                    "{}读取 {}",
                    if items[start..index].iter().any(|item| item.running) {
                        "正在"
                    } else {
                        "已"
                    },
                    ordered.join(", ")
                ),
                operations: (start..index).collect(),
            });
            continue;
        }
        for (label, (icon, title)) in op.labels().into_iter().enumerate() {
            rows.push(DetailLabel {
                operation: index,
                label,
                icon,
                title,
                operations: vec![index],
            });
        }
        index += 1;
    }
    rows
}
impl Chat {
    pub(super) fn expanded_work(&self) -> std::collections::HashSet<(String, String)> {
        self.expanded
            .iter()
            .filter_map(|i| self.work.get(i)?.identity())
            .map(|(turn, id)| (turn.to_owned(), id.to_owned()))
            .collect()
    }
    pub(super) fn restore_expanded_work(
        &mut self,
        ids: &std::collections::HashSet<(String, String)>,
    ) {
        if ids.is_empty() {
            return;
        }
        for (&i, group) in &self.work {
            if let Some((turn, id)) = group.identity()
                && ids.contains(&(turn.to_owned(), id.to_owned()))
            {
                self.expanded.insert(i);
            }
        }
    }
    fn operation_location(&self, turn: &str, id: &str) -> Option<(usize, usize)> {
        if id.is_empty() {
            return None;
        }
        self.work.iter().rev().find_map(|(&i, g)| {
            g.items
                .iter()
                .position(|op| op.id == id && op.turn == turn)
                .map(|j| (i, j))
        })
    }
    pub(super) fn append_output(&mut self, turn: &str, id: &str, delta: &str, progress: bool) {
        let Some((i, j)) = self.operation_location(turn, id) else {
            return;
        };
        let group = self.work.get_mut(&i).unwrap();
        let op = &mut group.items[j];
        if !op.running {
            return;
        }
        if progress && !op.detail.is_empty() {
            op.detail.push('\n')
        }
        op.detail.push_str(delta);
    }
    pub(super) fn record_operation(&mut self, mut op: Operation) {
        let existing = self.operation_location(&op.turn, &op.id);
        let i = existing
            .map(|(i, _)| i)
            .or_else(|| {
                let i = self.messages.len().checked_sub(1)?;
                self.work.get(&i).filter(|g| g.can_append(&op)).map(|_| i)
            })
            .unwrap_or_else(|| {
                self.push("操作".into(), String::new());
                self.messages.len() - 1
            });
        let group = self.work.entry(i).or_default();
        if let Some((_, j)) = existing {
            let prev = &mut group.items[j];
            if !prev.running && op.running {
                return;
            }
            if op.detail.is_empty() {
                op.detail = std::mem::take(&mut prev.detail)
            }
            if op.syntax.is_empty() {
                op.syntax = std::mem::take(&mut prev.syntax);
            }
            if op.actions.is_empty() && !prev.actions.is_empty() {
                op.files = std::mem::take(&mut prev.files);
                op.actions = std::mem::take(&mut prev.actions);
                op.commands = std::mem::take(&mut prev.commands);
                op.phrase = std::mem::take(&mut prev.phrase);
            }
            if op.images.is_empty() {
                op.images = std::mem::take(&mut prev.images);
            }
            if op.input.is_empty() {
                op.input = std::mem::take(&mut prev.input);
            }
            if op.title.is_empty() {
                op.title = std::mem::take(&mut prev.title);
            }
            *prev = op;
        } else {
            group.items.push(op);
        }
        self.messages[i].1 = group.refresh();
        self.remeasure_message(i);
    }
    pub(super) fn finish_work(&mut self, failed: bool, interrupted: bool) {
        let mut changed = Vec::new();
        for (&i, group) in &mut self.work {
            if !group.running {
                continue;
            }
            for op in group.items.iter_mut().filter(|op| op.running) {
                op.running = false;
                op.failed |= failed;
                op.interrupted |= interrupted;
            }
            self.messages[i].1 = group.refresh();
            changed.push(i);
        }
        for i in changed {
            self.remeasure_message(i);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiline_commands_have_one_baseline_and_keep_full_input() {
        let item = json!({"type":"commandExecution","id":"c","command":"cat <<EOF\nabc\nEOF","commandActions":[{"type":"unknown","command":"cat <<EOF\r\nabc\nEOF"}]});
        let op = Operation::parse(&item, "turn", false).unwrap();
        assert_eq!(op.labels()[0].1, "已运行 cat <<EOF");
        assert_eq!(op.input, "cat <<EOF\nabc\nEOF");
    }

    #[test]
    fn totals_group_paths_and_ignore_rejected_or_pending_edits() {
        let mut chat = Chat::default();
        let patch = json!({"turnId":"a","itemId":"x","changes":[
            {"path":"src/界面.rs","kind":"update","diff":"--- a\n+++ b\n@@ -1 +1 @@\n-old\n+new"},
            {"path":"src/界面.rs","kind":"update","diff":"+more"},
            {"path":"docs.md","kind":"add","diff":"one\ntwo\n"},
            {"path":"old.md","kind":"delete","diff":"old"}]});
        chat.record_operation(Operation::patch(&patch).unwrap());
        chat.record_operation(
            Operation::parse(
                &json!({"type":"fileChange","id":"x","status":"completed"}),
                "a",
                false,
            )
            .unwrap(),
        );
        chat.record_operation(Operation::parse(&json!({"type":"fileChange","id":"y","status":"declined","changes":[{"path":"skip","kind":"add","diff":"text"}]}), "a", false).unwrap());
        assert_eq!(chat.work[&0].items[0].labels().len(), 1);
        assert_eq!(
            chat.work[&0].items[0].change_lines(0),
            Some(ChangeLines {
                added: 2,
                removed: 1
            })
        );
        assert_eq!(
            chat.work[&0].items[0].labels()[0].1,
            "已变更 3 个文件 · 界面.rs +2, −1 · docs.md +2 · old.md −1"
        );
    }

    #[test]
    fn file_change_preview_keeps_source_syntax_ranges() {
        let diff = "--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1 +1 @@\n-pub fn old() {}\n+pub fn ready() -> bool { true }\n";
        let running = Operation::parse(
            &json!({
                "type":"fileChange",
                "id":"syntax-preview-running",
                "status":"inProgress",
                "changes":[{"path":"src/main.rs","kind":"update","diff":diff}]
            }),
            "turn",
            true,
        )
        .unwrap();
        assert!(running.syntax.is_empty());

        let item = json!({
            "type":"fileChange",
            "id":"syntax-preview",
            "status":"completed",
            "changes":[{
                "path":"src/main.rs",
                "kind":"update",
                "diff":diff
            }]
        });
        let op = Operation::parse(&item, "turn", false).unwrap();
        let word = op.detail.find("fn ").unwrap();
        assert!(
            op.syntax
                .iter()
                .any(|span| { span.range.contains(&word) && span.role == syntax::Role::Keyword })
        );
        let string = op.detail.find("ready").unwrap();
        assert!(op.syntax.iter().any(|span| span.range.contains(&string)));
    }

    #[test]
    fn compaction_uses_server_title_when_present() {
        let op = Operation::parse(
            &json!({
                "type":"contextCompaction",
                "id":"compact",
                "status":"inProgress",
                "title":"服务端提供的状态标题"
            }),
            "turn",
            false,
        )
        .unwrap();
        assert_eq!(op.label(), "正在服务端提供的状态标题");
    }

    #[test]
    fn late_completion_updates_the_original_row_and_does_not_join_turns() {
        let mut chat = Chat::default();
        let item = json!({"type":"commandExecution","id":"first","command":"cargo check","aggregatedOutput":"文".repeat(30000)});
        let second = json!({"type":"commandExecution","id":"second","command":"cargo test"});
        for (value, turn, start) in [
            (&item, "a", true),
            (&second, "a", false),
            (&item, "b", true),
            (&item, "a", false),
        ] {
            chat.handle(Event::Work(Operation::parse(value, turn, start).unwrap()));
        }
        assert_eq!(chat.messages.len(), 2);
        assert_eq!(chat.messages[0].1, "执行了 2 条命令");
        assert!(chat.work[&0].items[0].detail.ends_with("文"));
        assert!(chat.work[&1].items[0].running);
        chat.handle(Event::Cancelled);
        assert!(chat.work[&1].items[0].interrupted);
        assert!(chat.work[&1].items[0].label().starts_with("已中断"));
    }
    #[test]
    fn snapshot_retains_file_changes_and_drops_stale_operations() {
        let mut chat = Chat {
            read_only: true,
            ..Default::default()
        };
        let item = json!({"type":"fileChange","id":"change","changes":[{"path":"src/lib.rs","kind":{"type":"add"},"diff":"+line"}]});
        chat.handle(Event::Snapshot(vec![Event::Work(
            Operation::parse(&item, "a", false).unwrap(),
        )]));
        assert!(chat.work[&0].items[0].detail.contains("+line"));
        chat.handle(Event::Snapshot(vec![Event::Text(
            "你".into(),
            "hello".into(),
        )]));
        assert!(chat.work.is_empty());
    }
    #[test]
    fn completed_failed_and_stopped_turns_are_distinct() -> Result<()> {
        for (status, failed, interrupted) in [
            ("completed", false, false),
            ("failed", true, false),
            ("interrupted", false, true),
        ] {
            let mut chat = Chat {
                busy: true,
                ..Default::default()
            };
            let mut state = Protocol {
                thread: Some("x".into()),
                turn: Some("a".into()),
                ..Default::default()
            };
            let (tx, rx) = async_channel::bounded(10);
            let mut out = vec![];
            for msg in [
                json!({"method":"item/started","params":{"threadId":"x","turnId":"a","item":{"type":"commandExecution","command":"cargo check","id":"cmd"}}}),
                json!({"method":"item/commandExecution/outputDelta","params":{"threadId":"x","turnId":"a","itemId":"cmd","delta":"检查中"}}),
                json!({"method":"turn/completed","params":{"threadId":"x","turn":{"id":"a","status":status}}}),
                json!({"method":"item/commandExecution/outputDelta","params":{"threadId":"x","turnId":"a","itemId":"cmd","delta":"stale"}}),
            ] {
                state.receive(msg, std::path::Path::new("/tmp"), None, &mut out, &tx)?;
            }
            assert_eq!(rx.len(), 3);
            while let Ok(event) = rx.try_recv() {
                chat.handle(event);
            }
            let op = &chat.work[&0].items[0];
            assert_eq!(op.detail, "检查中");
            assert_eq!(
                (op.running, op.failed, op.interrupted),
                (false, failed, interrupted)
            );
            assert_eq!(
                (chat.busy, chat.failed, chat.interrupted, chat.completed),
                (false, failed, interrupted, !failed && !interrupted)
            );
        }
        Ok(())
    }
    #[test]
    fn mixed_commands_show_each_action_in_order_with_one_shared_preview() {
        let item = json!({
            "type": "commandExecution", "id": "inspect", "status": "completed",
            "command": "cat palette.rs app.rs lsp.rs panels.rs && find panels",
            "commandActions": [
                {"type":"read","path":"src/app/palette.rs"},
                {"type":"read","path":"src/app.rs"},
                {"type":"read","path":"src/app/lsp.rs"},
                {"type":"read","path":"src/app/view/panels.rs"},
                {"type":"listFiles","path":"src/app/view/panels"}
            ]
        });
        let mut chat = Chat::default();
        chat.handle(Event::Work(Operation::parse(&item, "t", false).unwrap()));
        assert_eq!(chat.messages[0].1, "已读取 4 个文件 · 已列出文件");
        let group = &chat.work[&0];
        assert_eq!(group.items.len(), 1);
        assert_eq!(
            group.items[0].labels(),
            [
                ("book", "已读取 palette.rs".into()),
                ("book", "已读取 app.rs".into()),
                ("book", "已读取 lsp.rs".into()),
                ("book", "已读取 panels.rs".into()),
                ("folder", "已浏览 panels".into()),
            ]
        );
    }

    #[test]
    fn pure_reads_list_distinct_names_once_in_first_seen_order() {
        let op = Operation::parse(&json!({
            "type":"commandExecution","id":"read","status":"completed",
            "commandActions":[{"type":"read","name":"b.rs"},{"type":"read","name":"a.rs"},{"type":"read","name":"b.rs"}]
        }), "t", false).unwrap();
        assert_eq!(op.labels(), [("book", "已读取 b.rs, a.rs".into())]);
    }

    #[test]
    fn adjacent_read_commands_coalesce_but_mixed_actions_stay_in_order() {
        let mut chat = Chat::default();
        for (id, actions) in [
            ("one", json!([{"type":"read","path":"src/b.rs"}])),
            (
                "two",
                json!([{"type":"read","path":"src/a.rs"},{"type":"read","path":"src/b.rs"}]),
            ),
            (
                "three",
                json!([{"type":"search","path":"src","query":"needle"},{"type":"read","path":"src/c.rs"}]),
            ),
        ] {
            chat.handle(Event::Work(Operation::parse(&json!({
                "type":"commandExecution","id":id,"status":"completed","commandActions":actions
            }), "t", false).unwrap()));
        }
        assert_eq!(
            chat.work[&0]
                .detail_rows()
                .iter()
                .map(|row| row.title.as_str())
                .collect::<Vec<_>>(),
            [
                "已读取 b.rs, a.rs",
                "已搜索 src 中的“needle”",
                "已读取 c.rs",
            ]
        );
        assert_eq!(chat.work[&0].detail_rows()[0].operations, [0, 1]);
        let owner = (Uuid::new_v4(), Uuid::new_v4());
        let preview = Operation::preview_many(
            owner,
            &[&chat.work[&0].items[0], &chat.work[&0].items[1]],
            "已读取 b.rs, a.rs".into(),
        );
        assert_eq!(preview.resolve_all(owner, &chat).unwrap().len(), 2);
    }

    #[test]
    fn actions_and_unique_changes_survive_sparse_completion() {
        let mut chat = Chat::default();
        let first = json!({"type":"commandExecution","id":"1","command":"/bin/zsh -lc 'cat x'","commandActions":[{"type":"read","path":"/tmp/x"},{"type":"read","name":"x"},{"type":"search","path":"src","query":"abc"},{"type":"listFiles","path":"tests"}]});
        chat.handle(Event::Work(Operation::parse(&first, "a", true).unwrap()));
        assert_eq!(chat.messages[0].1, "正在浏览 tests");
        chat.append_output("a", "1", &"文".repeat(30000), false);
        chat.append_output("a", "1", "末尾", false);
        let completion = json!({"type":"commandExecution","id":"1","status":"completed","aggregatedOutput":null});
        chat.handle(Event::Work(
            Operation::parse(&completion, "a", false).unwrap(),
        ));
        let op = &chat.work[&0].items[0];
        assert!(op.detail.ends_with("末尾"));
        assert_eq!(op.title, "cat x");
        assert_eq!(
            op.labels(),
            [
                ("book", "已读取 x".into()),
                ("book", "已读取 x".into()),
                ("magnifyingglass", "已搜索 src 中的“abc”".into()),
                ("folder", "已浏览 tests".into()),
            ]
        );
        assert_eq!(
            chat.messages[0].1,
            "已读取 1 个文件 · 已搜索文件 1 次 · 已列出文件"
        );
        let patch = json!({"turnId":"b","itemId":"2","changes":[{"kind":{"type":"add"},"path":"x","diff":"hello"},{"kind":{"type":"add"},"path":"x"},{"kind":{"type":"update","move_path":"z"},"path":"y"}]});
        chat.handle(Event::Work(Operation::patch(&patch).unwrap()));
        let end = json!({"type":"fileChange","id":"2","status":"completed","changes":[]});
        chat.handle(Event::Work(Operation::parse(&end, "b", false).unwrap()));
        assert_eq!(chat.messages[1].1, "新增了 1 个文件 · 重命名了 1 个文件");
        assert!(chat.work[&1].items[0].detail.contains("hello"));
    }

    #[test]
    fn consecutive_read_search_and_list_items_share_one_work_row() {
        let mut chat = Chat::default();
        for n in 0..80 {
            let (kind, path, query) = match n % 3 {
                0 => ("read", format!("src/file-{n}.rs"), "".to_owned()),
                1 => ("search", "src".to_owned(), format!("needle-{n}")),
                _ => ("listFiles", format!("src/dir-{n}"), "".to_owned()),
            };
            let item = json!({
                "id": format!("operation-{n}"),
                "type": "commandExecution",
                "command": format!("tool-{n}"),
                "commandActions": [{
                    "type": kind,
                    "path": path,
                    "query": query
                }],
                "status": "completed"
            });
            chat.handle(Event::Work(
                Operation::parse(&item, "same-turn", false).unwrap(),
            ));
        }

        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.work.len(), 1);
        assert_eq!(chat.work[&0].items.len(), 80);
        assert_eq!(
            chat.messages[0].1,
            "已读取 27 个文件 · 已搜索文件 27 次 · 已列出文件 26 次"
        );
    }

    #[test]
    fn a_message_breaks_a_work_run_even_when_the_turn_is_the_same() {
        let mut chat = Chat::default();
        let operation = |id: &str| {
            Operation::parse(
                &json!({
                    "id": id,
                    "type": "commandExecution",
                    "command": id,
                    "commandActions": [{"type": "read", "path": format!("{id}.rs")}],
                    "status": "completed"
                }),
                "same-turn",
                false,
            )
            .unwrap()
        };

        chat.handle(Event::Work(operation("before")));
        chat.handle(Event::Text("Codex".into(), "中间消息".into()));
        chat.handle(Event::Work(operation("after")));

        assert_eq!(chat.messages.len(), 3);
        assert_eq!(chat.work.len(), 2);
        assert_eq!(chat.messages[0].1, "已读取 1 个文件");
        assert_eq!(chat.messages[2].1, "已读取 1 个文件");
    }

    #[test]
    fn snapshot_replay_keeps_a_contiguous_work_run_together() {
        let mut chat = Chat {
            read_only: true,
            ..Default::default()
        };
        let events = (0..3)
            .map(|n| {
                Event::Work(
                    Operation::parse(
                        &json!({
                            "id": format!("snapshot-{n}"),
                            "type": "commandExecution",
                            "command": format!("cat {n}"),
                            "commandActions": [{"type": "read", "path": format!("{n}.md")}],
                            "status": "completed"
                        }),
                        "snapshot-turn",
                        false,
                    )
                    .unwrap(),
                )
            })
            .collect();

        chat.handle(Event::Snapshot(events));
        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.work[&0].items.len(), 3);
        assert_eq!(chat.messages[0].1, "已读取 3 个文件");
    }

    #[test]
    fn preview_tracks_only_the_selected_operation_across_snapshots() {
        let mut chat = Chat {
            read_only: true,
            ..Default::default()
        };
        let owner = (Uuid::new_v4(), Uuid::new_v4());
        let item = json!({"id":"cmd","type":"commandExecution","command":"cat a; ls src","commandActions":[{"type":"read","path":"a"},{"type":"listFiles","path":"src"}]});
        let op = |turn| Event::Work(Operation::parse(&item, turn, true).unwrap());
        chat.handle(Event::Snapshot(vec![op("a")]));
        let key = chat.work[&0].items[0].preview(owner);
        chat.handle(Event::Snapshot(vec![op("b"), op("a")]));
        chat.append_output("a", "cmd", "最新结果", false);
        let end = json!({"id":"cmd","type":"commandExecution","status":"completed","exitCode":1,"durationMs":553});
        chat.handle(Event::Work(Operation::parse(&end, "a", false).unwrap()));
        let current = key.resolve(owner, &chat).unwrap();
        assert_eq!(current.detail, "最新结果");
        assert_eq!(current.exit_code, Some(1));
        assert_eq!(current.input, "cat a; ls src");
        assert_eq!(
            current
                .labels()
                .into_iter()
                .map(|s| s.1)
                .collect::<Vec<_>>(),
            ["读取 a", "浏览 src（命令退出码 1）"]
        );
        assert!(key.resolve((owner.0, Uuid::new_v4()), &chat).is_none());
        chat.handle(Event::Snapshot(vec![op("b")]));
        assert!(key.resolve(owner, &chat).is_none());
    }
    #[test]
    fn search_exit_one_is_reported_without_marking_a_command_failed() {
        let op = Operation::parse(
            &json!({
                "type":"commandExecution","id":"search","status":"completed","exitCode":1,
                "commandActions":[{"type":"search","path":"src","query":"missing"}]
            }),
            "t",
            false,
        )
        .unwrap();
        assert!(!op.failed);
        assert_eq!(
            op.labels(),
            [(
                "magnifyingglass",
                "已搜索 src 中的“missing”（命令退出码 1）".into()
            )]
        );
    }
    #[test]
    fn follow_keeps_disclosures_by_identity_after_rows_move() {
        let mut chat = Chat {
            read_only: true,
            ..Default::default()
        };
        let item = json!({"type":"mcpToolCall","server":"tools","tool":"inspect","id":"one"});
        let op = |turn| Event::Work(Operation::parse(&item, turn, false).unwrap());
        chat.handle(Event::Snapshot(vec![op("a")]));
        chat.expanded.insert(0);
        chat.handle(Event::Snapshot(vec![op("b"), op("a")]));
        assert_eq!(chat.expanded.iter().copied().collect::<Vec<_>>(), [1]);
        chat.handle(Event::Snapshot(vec![op("b")]));
        assert!(chat.expanded.is_empty());
    }

    #[test]
    fn generated_image_keeps_pixels_when_the_saved_path_is_stale() {
        let op = Operation::parse(
            &json!({"id":"image","type":"imageGeneration","savedPath":"/missing/old.png","result":"AQID"}),
            "turn", false,
        ).unwrap();
        assert_eq!(op.images.len(), 1);
        assert_eq!(&*op.images[0], "data:image/png;base64,AQID");
    }

    #[test]
    fn work_image_variants_keep_local_references_and_embedded_data() {
        let local = Operation::parse(
            &json!({"id":"image","type":"imageView","path":"assets/screen.png"}),
            "turn",
            false,
        )
        .unwrap();
        assert_eq!(&*local.images[0], "assets/screen.png");

        let embedded = Operation::parse(
            &json!({
                "id":"output",
                "type":"functionCallOutput",
                "output":[{"type":"output_image","mimeType":"image/png","data":"AQID"}]
            }),
            "turn",
            false,
        )
        .unwrap();
        assert_eq!(&*embedded.images[0], "data:image/png;base64,AQID");
    }

    #[test]
    fn workbench_keeps_tool_output_larger_than_sixty_four_mib() {
        let output = "x".repeat(64 * 1024 * 1024 + 4096);
        let operation = Operation::parse(
            &json!({
                "id": "large-output",
                "type": "commandExecution",
                "command": "cat large.log",
                "aggregatedOutput": output,
                "status": "completed"
            }),
            "turn",
            false,
        )
        .unwrap();
        assert!(operation.detail.len() > 64 * 1024 * 1024);
    }
}

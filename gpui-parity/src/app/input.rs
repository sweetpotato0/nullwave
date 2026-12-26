use super::*;
use gpui::{
    ElementInputHandler, EntityInputHandler, KeyDownEvent, Pixels, Point, UTF16Selection, canvas,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
mod surface;

#[derive(Default)]
pub(super) struct InputState {
    // Byte offsets within the uncommitted text. The underlying selection stays
    // intact until the input method commits or cancels the replacement.
    marked_selection: Range<usize>,
    reversed: bool,
    layout: std::rc::Rc<std::cell::RefCell<Option<surface::Layout>>>,
    scroll: gpui::ScrollHandle,
    dragging: bool,
    vertical_x: Option<Pixels>,
    hidden: bool,
    timer: Option<gpui::Task<()>>,
}

fn from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf8(text, range.start);
    let end = if range.start < range.end {
        utf8(text, range.end)
    } else {
        start
    };
    start..end
}
fn to_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    start..start + text[range].encode_utf16().count()
}
fn utf8(text: &str, offset: usize) -> usize {
    if offset >= text.len() {
        return text.len();
    }
    let mut units = 0;
    for (i, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > offset {
            return i;
        }
    }
    text.len()
}
// Return the replacement span and text for a Markdown list continuation.
fn list_break(text: &str, at: usize) -> Option<(Range<usize>, String)> {
    static ITEM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^([ \t]*)(?:([-*+])|([0-9]{1,9})([.)、）]))([ \t]*)(\[[ xX]\][ \t]+)?")
            .unwrap()
    });
    let start = text[..at].rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let end = text[at..].find(['\n', '\r']).map_or(text.len(), |i| at + i);
    let line = &text[start..end];
    let item = ITEM.captures(line)?;
    let separator = item.get(4).map_or("", |m| m.as_str());
    if item[5].is_empty() && !matches!(separator, "、" | "）") {
        return None;
    }
    let body = item[0].len();
    if line[body..].trim().is_empty() && at >= start + item[0].trim_end().len() {
        return Some((start..end, String::new()));
    }
    if at < start + body {
        return None;
    }
    let marker = match item.get(2) {
        Some(bullet) => bullet.as_str().to_owned(),
        None => format!("{}{separator}", item[3].parse::<u32>().ok()? + 1),
    };
    let task = item
        .get(6)
        .map_or(String::new(), |m| format!("[ ]{}", &m.as_str()[3..]));
    Some((at..at, format!("\n{}{marker}{}{task}", &item[1], &item[5])))
}
fn shortcut(k: &gpui::Keystroke) -> Option<Action> {
    let m = k.modifiers;
    if !m.platform {
        return None;
    }
    Some(match (m.shift, k.key.as_str()) {
        (true, "o") => Action::Open,
        (true, "n") => Action::Create,
        (true, "m") => Action::Panel(Panel::Overview),
        (true, "u") => Action::Panel(Panel::Usage),
        (true, "w") => Action::Panel(Panel::Room),
        (true, "a") => Action::Panel(Panel::Archive),
        (true, "r") => Action::Panel(Panel::Scheduled),
        (true, "j") => Action::Split,
        (true, "p") => Action::Panel(Panel::Tools),
        (true, "t") => Action::Launch(0),
        (true, "c") => Action::Launch(1),
        (false, "n") => Action::NewChat,
        (false, "t") => Action::Launch(2),
        (false, "d") => Action::Panel(Panel::Prompts),
        (false, "k") => Action::Panel(Panel::Commands),
        (false, ",") => Action::Panel(Panel::Settings),
        (false, "\\") => Action::Sidebar,
        (false, "1") => Action::Focus,
        (false, "left") if m.alt => Action::Step(-1),
        (false, "right") if m.alt => Action::Step(1),
        _ => return None,
    })
}
impl NullwaveApp {
    pub(super) fn choose_tool(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(&tool) = visible_tools(self.visible).get(index) {
            self.tool_cursor = index;
            if self.tools[tool].is_some() {
                self.act(Action::Launch(tool), cx)
            } else {
                cx.notify();
            }
        }
    }
    fn buffer(&self, field: Field) -> &str {
        match field {
            Field::FontSearch => &self.typography.query,
            Field::WeChatCode => &self.wechat.code,
            Field::WeChatMessage => &self.wechat.message,
            Field::Answer(i) => self
                .chat()
                .and_then(|c| c.questions.front()?.items.get(i))
                .map_or("", |q| q.text.as_str()),
            Field::Filter => &self.filter,
            Field::DocumentFind => self.project().map_or("", |p| &p.browser.find.query),
            Field::Find => self.project().map_or("", |p| &p.browser.query),
            Field::ProjectName => &self.new_project.name,
            Field::Handoff => &self.handoff.brief,
            Field::Command => &self.command,
            Field::SessionTitle => &self.session_menu.name,
            Field::ScheduleName => self.schedule.form.as_ref().map_or("", |f| &f.task.name),
            Field::SchedulePrompt => self.schedule.form.as_ref().map_or("", |f| &f.task.prompt),
            Field::ScheduleModel => self
                .schedule
                .form
                .as_ref()
                .and_then(|f| f.task.model.as_deref())
                .unwrap_or_default(),
            Field::RoomSearch => &self.room.query,
            Field::RoomTitle => &self.room_title,
            Field::RoomObjective => &self.room_objective,
            Field::RoomSuccess => &self.room_success,
            Field::RoomAgentRole => &self.room_agent_role,
            Field::RoomAgentName => &self.room_agent_name,
            Field::RoomAgentCapability => &self.room_agent_capability,
            Field::RoomAgentModel => &self.room_agent_model,
            Field::RoomMessage => &self.room_message,
            Field::RoomReviewComment => &self.room_review_comment,
            Field::GitLensQuery => self
                .project()
                .map_or("", |project| &project.browser.lens.query),
            Field::GitLensHead => self
                .project()
                .map_or("", |project| &project.browser.gitlens_head),
            Field::CollaborationBudget(index) => self
                .collaboration_budget
                .get(index)
                .map_or("", String::as_str),
            Field::Composer => self.project().map_or("", |p| match p.active() {
                Some(Slot {
                    kind: Kind::Chat(c),
                    ..
                }) => &c.draft,
                _ => &p.draft,
            }),
            _ => "",
        }
    }
    fn buffer_mut(&mut self) -> Option<&mut String> {
        match self.field {
            Field::FontSearch => Some(&mut self.typography.query),
            Field::WeChatCode if matches!(self.wechat.state, wechat::State::Verifying(_)) => {
                Some(&mut self.wechat.code)
            }
            Field::WeChatMessage if self.wechat.can_reply() => Some(&mut self.wechat.message),
            Field::Answer(i) => Some(
                &mut self
                    .chat_mut()?
                    .questions
                    .front_mut()?
                    .items
                    .get_mut(i)?
                    .text,
            ),
            Field::Filter => Some(&mut self.filter),
            Field::DocumentFind => Some(&mut self.project_mut()?.browser.find.query),
            Field::Find => Some(&mut self.project_mut()?.browser.query),
            Field::Handoff if self.panel == Some(Panel::Handoff) => Some(&mut self.handoff.brief),
            Field::ProjectName if !self.new_project.busy => Some(&mut self.new_project.name),
            Field::Command => Some(&mut self.command),
            Field::SessionTitle
                if self.panel == Some(Panel::Rename) && !self.session_menu.saving =>
            {
                Some(&mut self.session_menu.name)
            }
            Field::ScheduleName => Some(&mut self.schedule.form.as_mut()?.task.name),
            Field::SchedulePrompt => Some(&mut self.schedule.form.as_mut()?.task.prompt),
            Field::ScheduleModel => Some(
                self.schedule
                    .form
                    .as_mut()?
                    .task
                    .model
                    .get_or_insert_default(),
            ),
            Field::RoomSearch => Some(&mut self.room.query),
            Field::RoomTitle => Some(&mut self.room_title),
            Field::RoomObjective => Some(&mut self.room_objective),
            Field::RoomSuccess => Some(&mut self.room_success),
            Field::RoomAgentRole => Some(&mut self.room_agent_role),
            Field::RoomAgentName => Some(&mut self.room_agent_name),
            Field::RoomAgentCapability => Some(&mut self.room_agent_capability),
            Field::RoomAgentModel => Some(&mut self.room_agent_model),
            Field::RoomMessage => Some(&mut self.room_message),
            Field::RoomReviewComment => Some(&mut self.room_review_comment),
            Field::GitLensQuery => Some(&mut self.project_mut()?.browser.lens.query),
            Field::GitLensHead => Some(&mut self.project_mut()?.browser.gitlens_head),
            Field::CollaborationBudget(index) => self.collaboration_budget.get_mut(index),
            Field::Composer => {
                let p = self.project_mut()?;
                if p.selected.is_none() {
                    Some(&mut p.draft)
                } else {
                    Some(&mut p.chat_mut().filter(|c| c.writable())?.draft)
                }
            }
            _ => None,
        }
    }
    pub(super) fn selected(&self) -> Range<usize> {
        let text = self.buffer(self.field);
        let end = text.floor_char_boundary(self.selection.end);
        text.floor_char_boundary(self.selection.start.min(end))..end
    }
    fn visible_input(&self) -> std::borrow::Cow<'_, str> {
        let mut text = std::borrow::Cow::Borrowed(self.buffer(self.field));
        if !self.marked.is_empty() {
            text.to_mut().replace_range(self.selected(), &self.marked);
        }
        text
    }
    pub(super) fn select_input(&mut self, anchor: usize, head: usize) {
        self.selection = anchor.min(head)..anchor.max(head);
        self.input_state.reversed = head < anchor;
        self.input_state.vertical_x = None;
        self.input_state.hidden = false;
        self.input_state.timer = None;
    }
    fn input_endpoints(&self) -> (usize, usize) {
        let r = self.selected();
        if self.input_state.reversed {
            (r.end, r.start)
        } else {
            (r.start, r.end)
        }
    }
    pub(super) fn input_target(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let focus = self.focus.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
            },
        )
        .absolute()
        .inset_0()
    }
    pub(super) fn input(
        &self,
        field: Field,
        hint: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let value = self.buffer(field);
        let selected = self.field == field;
        let r = self.selected();
        let mut text = value.to_owned();
        let empty = value.is_empty() && (!selected || self.marked.is_empty());
        let mut styles = vec![];
        if selected && !(field == Field::Command && empty) {
            if !self.marked.is_empty() {
                text.replace_range(r.clone(), &self.marked);
            } else if !r.is_empty() {
                styles.push((
                    r.clone(),
                    gpui::HighlightStyle {
                        background_color: Some(rgb(0x24525d).into()),
                        ..Default::default()
                    },
                ));
            } else {
                text.insert(r.start, '│');
                styles.push((
                    r.start..r.start + '│'.len_utf8(),
                    gpui::HighlightStyle {
                        color: Some(rgb(theme_accent()).into()),
                        ..Default::default()
                    },
                ));
            }
        }
        if field == Field::WeChatCode
            || matches!(field,Field::Answer(i) if self.chat().and_then(|c|c.questions.front()?.items.get(i)).is_some_and(|q|q.secret))
        {
            text = "•".repeat(text.chars().count());
            styles.clear();
        }
        if empty
            && field != Field::Command
            && (selected
                || !matches!(field, Field::Filter | Field::Composer)
                || self
                    .project()
                    .is_some_and(|p| field == Field::Composer && p.active().is_some()))
        {
            text.push_str(hint)
        }
        div()
            .id(hint)
            .role(gpui::Role::TextInput)
            .aria_label(hint)
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .flex()
            .when(
                !matches!(
                    field,
                    Field::SchedulePrompt
                        | Field::RoomMessage
                        | Field::RoomAgentCapability
                        | Field::Composer
                        | Field::Handoff
                ),
                |d| d.items_center().overflow_hidden(),
            )
            .when(
                matches!(
                    field,
                    Field::SchedulePrompt
                        | Field::RoomMessage
                        | Field::RoomAgentCapability
                        | Field::Composer
                        | Field::Handoff
                ),
                |d| {
                    d.overflow_y_scroll()
                        .when(field != Field::Composer, |d| d.items_start())
                        .when(field == Field::Composer, |d| d.items_center())
                },
            )
            .cursor_text()
            .text_color(rgb(if empty { theme_muted() } else { theme_text() }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, _, w, cx| {
                    app.commit_collaboration_budget(cx);
                    if field == Field::RoomSearch && app.room.quick_open_candidates.is_none() {
                        app.room.quick_open_candidates = Some(
                            app.collaboration
                                .iter()
                                .map(|task| task.id.clone())
                                .collect(),
                        );
                    }
                    app.focus(field);
                    w.focus(&app.focus, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .when(
                        !matches!(
                            field,
                            Field::SchedulePrompt
                                | Field::RoomMessage
                                | Field::RoomAgentCapability
                                | Field::Composer
                                | Field::Handoff
                        ),
                        |d| d.truncate().when(selected, |d| d.text_ellipsis_start()),
                    )
                    .when(
                        matches!(
                            field,
                            Field::SchedulePrompt
                                | Field::RoomMessage
                                | Field::RoomAgentCapability
                                | Field::Composer
                                | Field::Handoff
                        ),
                        |d| d.w_full().flex_none(),
                    )
                    .child(gpui::StyledText::new(text).with_highlights(styles)),
            )
            .when(selected, |d| d.child(self.input_target(cx)))
    }
    pub(super) fn append_composer_hint(&mut self, prefix: &'static str, cx: &mut Context<Self>) {
        if !self.marked.is_empty()
            || self.project().is_none_or(|p| {
                p.files || (p.selected.is_some() && !p.chat().is_some_and(Chat::writable))
            })
        {
            return;
        }
        self.focus(Field::Composer);
        let r = self.selected();
        let text = self.buffer(Field::Composer);
        let separator = if prefix == "/" { "\n" } else { " " };
        let needs_gap = |c: char| {
            if prefix == "/" {
                c != '\n'
            } else {
                !c.is_whitespace()
            }
        };
        let mut insertion = String::new();
        if text[..r.start].ends_with(needs_gap) {
            insertion.push_str(separator);
        }
        insertion.push_str(prefix);
        let cursor = r.start + insertion.len();
        let gap_after = text[r.end..].starts_with(needs_gap);
        if gap_after {
            insertion.push_str(separator);
        }
        self.insert(&insertion, None, false, cx);
        if gap_after {
            self.select_input(cursor, cursor);
            self.complete(cx);
        }
    }
    fn insert(
        &mut self,
        text: &str,
        range: Option<Range<usize>>,
        paste: bool,
        cx: &mut Context<Self>,
    ) {
        self.marked.clear();
        if let Field::Terminal(id) = self.field {
            if let Some(t) = self.terminal_mut(id)
                && let Err(e) = t.write(text.as_bytes().to_vec(), paste)
            {
                self.notice = e.to_string()
            }
        } else {
            let limit = if self.field == Field::WeChatCode {
                if !text.bytes().all(|b| b.is_ascii_digit()) {
                    return;
                }
                12
            } else if self.field == Field::Composer {
                usize::MAX
            } else if self.field == Field::RoomMessage {
                workbench_core::collaboration::protocol::MAX_CONTENT_BYTES
            } else if matches!(
                self.field,
                Field::Handoff
                    | Field::SchedulePrompt
                    | Field::RoomObjective
                    | Field::WeChatMessage
            ) {
                65536
            } else if matches!(
                self.field,
                Field::RoomSuccess
                    | Field::RoomAgentRole
                    | Field::RoomAgentName
                    | Field::RoomAgentCapability
                    | Field::RoomAgentModel
                    | Field::RoomReviewComment
            ) {
                if self.field == Field::RoomAgentCapability {
                    16_384
                } else if self.field == Field::RoomAgentModel {
                    256
                } else {
                    8192
                }
            } else {
                1024
            };
            let selected = self.selected();
            let budget_input = matches!(self.field, Field::CollaborationBudget(_));
            let Some(buf) = self.buffer_mut() else { return };
            let r = range
                .map(|r| utf8(buf, r.start)..utf8(buf, r.end))
                .unwrap_or(selected);
            if r.start > r.end || buf.len() - r.len() + text.len() > limit {
                self.notice = format!("输入上限为 {limit} 字节");
                cx.notify();
                return;
            }
            if budget_input {
                let mut candidate = buf.clone();
                candidate.replace_range(r.clone(), text);
                if candidate.len() > 32
                    || !candidate
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b'.')
                    || candidate.bytes().filter(|byte| *byte == b'.').count() > 1
                {
                    self.notice = "请输入不超过 32 个字符的非负数字".into();
                    cx.notify();
                    return;
                }
            }
            let cursor = r.start + text.len();
            buf.replace_range(r, text);
            self.select_input(cursor, cursor);
            if self.field == Field::ProjectName {
                self.new_project.message = None;
            }
            if self.field == Field::GitLensHead
                && let Some(p) = self.project_mut()
            {
                p.browser.lens.invalidate_comparison();
            }
            if self.field == Field::Find {
                self.search(cx);
            }
            if self.field == Field::DocumentFind {
                self.find_matches(cx);
            }
            if self.field == Field::Composer {
                self.complete(cx);
            }
            if self.field == Field::RoomMessage {
                let query = self
                    .selection
                    .is_empty()
                    .then(|| self.room_message.split_whitespace().last())
                    .flatten()
                    .and_then(|token| token.strip_prefix('@'))
                    .filter(|query| !query.contains('@'))
                    .map(str::to_owned);
                self.room_mention_picker_open = query.is_some();
                self.room_mention_query = query.unwrap_or_default();
            }
            if self.field == Field::Command {
                self.command_cursor = 0;
                self.command_hover = None;
                self.command_scroll.set_offset(Default::default());
            }
        }
        cx.notify();
    }
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &event.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if self.gallery.is_some() {
            match key {
                "escape" => self.gallery = None,
                "left" => self.step_gallery(-1, cx),
                "right" => self.step_gallery(1, cx),
                "c" if m.platform => self.copy_selected_image(cx),
                _ => {}
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.panel.is_none()
            && self.activity_preview.is_some()
            && key == "escape"
            && self.marked.is_empty()
        {
            self.activity_preview = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.panel == Some(Panel::Scheduled)
            && self.marked.is_empty()
            && key == "escape"
            && self.schedule.dismiss()
        {
            self.focus(Field::None);
        } else if self.panel == Some(Panel::Scheduled)
            && self.schedule.form.is_some()
            && key == "enter"
            && m.platform
        {
            self.save_schedule();
        } else if self.panel.is_none() && self.marked.is_empty() && self.file_key(k, window, cx) {
        } else if let Some(action) = shortcut(k) {
            if !self.files_only {
                self.act(action, cx)
            }
        } else if !self.marked.is_empty() {
            return;
        } else if key == "escape"
            && self.panel == Some(Panel::Archive)
            && self.archive_delete.is_some()
        {
            self.archive_delete = None;
        } else if key == "escape" && self.panel == Some(Panel::Usage) && self.usage.menu.is_some() {
            self.usage.menu = None;
        } else if key == "escape"
            && self.panel == Some(Panel::Room)
            && (self.room_form
                || self.room_invite_form
                || self.room_agent_menu
                || self.room_mention_picker_open
                || self.room.dock_open
                || self.field == Field::RoomSearch
                || self.room_section != RoomSection::Tasks)
        {
            if self.room_form {
                self.room_form = false;
            } else if self.room_invite_form {
                self.room_invite_form = false;
            } else if self.room_mention_picker_open {
                self.room_mention_picker_open = false;
            } else if self.room_agent_menu {
                self.room_agent_menu = false;
            } else if self.room.dock_open {
                self.room.dock_open = false;
            } else if self.field == Field::RoomSearch {
                self.room.query.clear();
                self.room.quick_open_candidates = None;
            } else {
                self.room_navigate(RoomSection::Tasks, cx);
            }
            self.focus(Field::None);
        } else if self.panel == Some(Panel::Room)
            && self.field == Field::None
            && self.room.dock_open
            && matches!(key, "up" | "down" | "enter")
        {
            if key == "enter" {
                if let Some(id) = self.room.dock_cursor.clone()
                    && let Some(run) = self
                        .collaboration_snapshot
                        .as_ref()
                        .and_then(|snapshot| snapshot.dock.iter().find(|run| run.id == id))
                        .cloned()
                {
                    self.room_show_run(&run, cx);
                }
            } else if let Some(id) = self.collaboration_snapshot.as_ref().and_then(|snapshot| {
                room::move_dock_cursor(
                    &snapshot.dock,
                    &self.room.dismissed_runs,
                    self.room.dock_cursor.as_deref(),
                    if key == "up" { -1 } else { 1 },
                )
            }) {
                self.room.dock_cursor = Some(id);
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
        } else if self.panel == Some(Panel::Room)
            && self.field == Field::None
            && matches!(key, "up" | "down" | "enter")
        {
            if key == "enter" {
                if let Some(id) = self.room.task_cursor.clone() {
                    self.room_show_task(&id, cx);
                }
            } else if let Some(id) =
                if let Some(candidates) = self.room.quick_open_candidates.as_deref() {
                    room::move_task_cursor_with_candidates(
                        &self.collaboration,
                        &self.room.collapsed,
                        &self.room.query,
                        self.room.filter,
                        self.room
                            .task_cursor
                            .as_deref()
                            .or(self.room_task_id.as_deref()),
                        if key == "up" { -1 } else { 1 },
                        Some(candidates),
                    )
                } else {
                    room::move_task_cursor(
                        &self.collaboration,
                        &self.room.collapsed,
                        &self.room.query,
                        self.room.filter,
                        self.room
                            .task_cursor
                            .as_deref()
                            .or(self.room_task_id.as_deref()),
                        if key == "up" { -1 } else { 1 },
                    )
                }
            {
                self.room.task_cursor = Some(id);
                cx.notify();
            }
            window.prevent_default();
            cx.stop_propagation();
        } else if key == "escape" && self.panel.is_some() {
            self.usage = Default::default();
            self.panel = None;
            self.panel_revision.cancel();
            self.focus(Field::None)
        } else if self.panel == Some(Panel::Tools) {
            let count = visible_tools(self.visible).len();
            match key {
                "left" | "up" => self.tool_cursor = (self.tool_cursor + count - 1) % count,
                "right" | "down" => self.tool_cursor = (self.tool_cursor + 1) % count,
                "tab" => {
                    self.tool_cursor =
                        (self.tool_cursor + if m.shift { count - 1 } else { 1 }) % count
                }
                "enter" => self.choose_tool(self.tool_cursor, cx),
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" => {
                    self.choose_tool(usize::from(key.as_bytes()[0] - b'1'), cx)
                }
                _ => return,
            }
        } else if self.field == Field::Command && matches!(key, "up" | "down") {
            let mut list = self.palette();
            list.step(if key == "up" { -1 } else { 1 });
            self.command_cursor = list.selected;
            let height = (f32::from(window.viewport_size().height) - 44.).min(446.)
                - palette::LIST_TOP
                - palette::FOOTER;
            let offset = list.reveal(-f32::from(self.command_scroll.offset().y), height);
            self.command_scroll.set_offset(point(px(0.), px(-offset)));
        } else if !m.platform && !m.shift && !m.alt && !m.control && self.picker_key(key, cx) {
        } else if key == "escape"
            && self.field == Field::Composer
            && self.chat().is_some_and(|c| c.busy)
        {
            self.chat_request(Some(Request::Stop), cx);
        } else if key == "tab"
            && self.field == Field::Composer
            && self.chat().is_some_and(|c| c.busy)
        {
            self.submit_composer(true, cx)
        } else if self.field == Field::None {
            if m.platform
                && key == "c"
                && let Some(text) = self.selected_transcript_text()
            {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
                return;
            }
            return;
        } else if m.platform && key == "v" {
            if self.field == Field::Composer && self.paste_image(cx) {
            } else if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                self.insert(&text, None, true, cx)
            }
        } else if let Field::Terminal(id) = self.field {
            if let Some(t) = self.terminal_mut(id) {
                if m.platform && key == "c" {
                    cx.write_to_clipboard(ClipboardItem::new_string(t.contents()))
                } else if let Some(bytes) = t.key(k) {
                    if let Err(e) = t.write(bytes, false) {
                        self.notice = e.to_string()
                    }
                } else {
                    return;
                }
            }
        } else if key == "escape" {
            self.focus(Field::None)
        } else if key == "enter" {
            match self.field {
                Field::CollaborationBudget(_) => self.commit_collaboration_budget(cx),
                Field::WeChatCode => self.verify_wechat(cx),
                Field::WeChatMessage => self.send_wechat(cx),
                Field::Answer(_) => self.answer(cx),
                Field::ProjectName => self.submit_new_project(cx),
                Field::Handoff if m.platform => self.submit_handoff(cx),
                Field::Handoff => self.insert("\n", None, false, cx),
                Field::Composer
                    if m.shift
                        || (store::flag("oneComposerCommandReturn", false) && !m.platform) =>
                {
                    let r = self.selected();
                    if r.is_empty()
                        && let Some((span, text)) = list_break(self.buffer(self.field), r.start)
                    {
                        self.selection = span;
                        self.insert(&text, None, false, cx)
                    } else {
                        self.insert("\n", None, false, cx)
                    }
                }
                Field::ScheduleName => self.focus(Field::SchedulePrompt),
                Field::SchedulePrompt => self.insert("\n", None, false, cx),
                Field::RoomSearch => {
                    if let Some(id) = self
                        .collaboration
                        .iter()
                        .find(|t| {
                            self.room.filter.matches(&t.status)
                                && t.title
                                    .to_lowercase()
                                    .contains(&self.room.query.trim().to_lowercase())
                        })
                        .map(|t| t.id.clone())
                    {
                        self.room_show_task(&id, cx);
                    }
                }
                Field::RoomTitle => self.focus(Field::RoomObjective),
                Field::RoomObjective if m.shift => self.insert("\n", None, false, cx),
                Field::RoomObjective => self.act(Action::RoomCreate, cx),
                Field::RoomMessage if m.shift => self.insert("\n", None, false, cx),
                Field::RoomMessage => self.act(Action::RoomSend, cx),
                Field::RoomAgentCapability if m.shift => self.insert("\n", None, false, cx),
                Field::GitLensQuery => self.focus(Field::None),
                Field::GitLensHead => self.act(Action::GitLensCompareRun, cx),
                Field::RoomSuccess => self.act(Action::RoomCreate, cx),
                Field::RoomAgentRole => self.focus(Field::RoomAgentName),
                Field::RoomAgentName => self.focus(Field::RoomAgentCapability),
                Field::RoomAgentCapability => self.focus(Field::RoomAgentModel),
                Field::RoomAgentModel => self.focus(Field::None),
                Field::SessionTitle => self.save_session_name(cx),
                Field::Composer => self.send(cx),
                Field::Find => self.search(cx),
                Field::Command => {
                    if let Some(command) = self.palette().current() {
                        self.act(command.action, cx)
                    }
                }
                _ => self.focus(Field::None),
            }
        } else {
            let value = self.buffer(self.field);
            let r = self.selected();
            let prev = || {
                value[..r.start]
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |(i, _)| i)
            };
            let next = || r.end + value[r.end..].graphemes(true).next().map_or(0, str::len);
            match key {
                "a" if m.platform => {
                    self.select_input(0, value.len());
                    self.picker = Default::default();
                }
                "c" | "x" if m.platform => {
                    if self.field != Field::WeChatCode {
                        cx.write_to_clipboard(ClipboardItem::new_string(value[r].to_owned()));
                    }
                    if key == "x" {
                        self.insert("", None, false, cx)
                    }
                }
                "left" | "right" | "up" | "down" | "home" | "end" => {
                    if !self.move_input(k, cx) {
                        return;
                    }
                }
                "backspace" | "delete" => {
                    if r.is_empty() {
                        self.selection = if key == "delete" {
                            r.start..next()
                        } else {
                            prev()..r.end
                        }
                    }
                    self.insert("", None, false, cx)
                }
                _ => return,
            }
        }
        window.prevent_default();
        cx.stop_propagation();
        window.notify_text_input_changed(&self.focus);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
    pub(super) fn commit_collaboration_budget(&mut self, cx: &mut Context<Self>) {
        let Field::CollaborationBudget(index) = self.field else {
            return;
        };
        let Some(key) = [
            "modelCost",
            "requestCount",
            "runtimeSeconds",
            "concurrency",
            "toolCalls",
        ]
        .get(index) else {
            self.focus(Field::None);
            return;
        };
        if let Some(value) = self.collaboration_budget.get(index) {
            store::set_string(&format!("nullwave.collaboration.budget.{key}"), value);
        }
        self.focus(Field::None);
        self.sync_collaboration_policy(cx);
    }
}
impl EntityInputHandler for NullwaveApp {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.visible_input();
        let bytes = from_utf16(&s, r);
        *adjusted = Some(to_utf16(&s, bytes.clone()));
        if self.field == Field::WeChatCode {
            return Some("•".repeat(s[bytes].chars().count()));
        }
        Some(s[bytes].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let mut range = to_utf16(self.buffer(self.field), self.selected());
        if !self.marked.is_empty() {
            let local = to_utf16(&self.marked, self.input_state.marked_selection.clone());
            range = range.start + local.start..range.start + local.end;
        }
        Some(UTF16Selection {
            range,
            reversed: self.input_state.reversed && self.marked.is_empty(),
        })
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        let text = self.buffer(self.field);
        let mut len = text.encode_utf16().count();
        if !self.marked.is_empty() {
            len -= text[self.selected()].encode_utf16().count();
            len += self.marked.encode_utf16().count();
        }
        Some(len)
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(mark) = self.marked_text_range(window, cx)
            && range.start >= mark.start
            && range.end <= mark.end
        {
            self.input_state.marked_selection = from_utf16(
                &self.marked,
                range.start - mark.start..range.end - mark.start,
            );
        } else {
            self.marked.clear();
            let bytes = from_utf16(self.buffer(self.field), range);
            self.select_input(bytes.start, bytes.end);
            if self.field == Field::Composer {
                self.complete(cx);
            }
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if self.marked.is_empty() {
            return None;
        }
        let i = self.buffer(self.field)[..self.selected().start]
            .encode_utf16()
            .count();
        Some(i..i + self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        if self.field == Field::Composer {
            self.complete(cx);
        }
        w.notify_text_input_changed(&self.focus);
        cx.notify()
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gallery.is_some() {
            return;
        }
        let range = if self.marked.is_empty() { r } else { None };
        self.insert(text, range, false, cx);
        w.notify_text_input_changed(&self.focus)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        replacement: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gallery.is_some() {
            return;
        }
        if self.marked.is_empty()
            && let Some(range) = replacement
        {
            let bytes = from_utf16(self.buffer(self.field), range);
            self.select_input(bytes.start, bytes.end);
        }
        self.marked = text[..text.floor_char_boundary(4096)].to_owned();
        let end = self.marked.len();
        self.input_state.marked_selection = selected
            .map(|range| from_utf16(&self.marked, range))
            .unwrap_or(end..end);
        if self.field == Field::Composer {
            if self.marked.is_empty() {
                self.complete(cx);
            } else {
                self.picker = Default::default();
            }
        }
        w.notify_text_input_changed(&self.focus);
        cx.notify()
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.input_state.layout.borrow();
        let Some(layout) = layout.as_ref() else {
            return Some(b);
        };
        let bytes = from_utf16(&self.visible_input(), range);
        layout.rect(bytes)
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let layout = self.input_state.layout.borrow();
        let layout = layout.as_ref()?;
        let text = self.visible_input();
        let index = text.floor_char_boundary(layout.hit(point));
        Some(text[..index].encode_utf16().count())
    }
}
#[test]
fn ime_splits_only_at_utf8_boundaries() {
    assert_eq!(utf8("中🦀文", 2), 3);
    assert_eq!(utf8("中🦀文", 3), 7);
    assert_eq!(utf8("中🦀文", 100), 10);
}

#[test]
fn composer_list_continuation_handles_caret_and_suffix() {
    for (left, right, expected) in [
        ("  9. 第一", "段", "  9. 第一\n  10. 段"),
        ("- [X]  做完", "", "- [X]  做完\n- [ ]  "),
        ("\t+ ", "内容", "\t+ \n\t+ 内容"),
        ("前文\n  - [ ] ", "  \n后文", "前文\n\n后文"),
        ("1、", "第一项", "1、\n2、第一项"),
        ("第一项\r\n2）第二项", "", "第一项\r\n2）第二项\n3）"),
    ] {
        let mut value = format!("{left}{right}");
        let (remove, insert) = list_break(&value, left.len()).unwrap();
        value.replace_range(remove, &insert);
        assert_eq!(value, expected);
    }
    for plain in ["2026.12.25", "-42", "--flag", "*强调*", "正文"] {
        assert!(list_break(plain, plain.len()).is_none());
    }
}

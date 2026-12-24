use super::*;
use gpui::{
    ElementInputHandler, EntityInputHandler, KeyDownEvent, Pixels, Point, UTF16Selection, canvas,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

fn utf8(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (i, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > offset {
            return i;
        }
    }
    text.len()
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
            Field::RoomTitle => &self.room_title,
            Field::RoomObjective => &self.room_objective,
            Field::RoomSuccess => &self.room_success,
            Field::RoomAgentRole => &self.room_agent_role,
            Field::RoomAgentName => &self.room_agent_name,
            Field::RoomAgentCapability => &self.room_agent_capability,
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
            Field::RoomTitle => Some(&mut self.room_title),
            Field::RoomObjective => Some(&mut self.room_objective),
            Field::RoomSuccess => Some(&mut self.room_success),
            Field::RoomAgentRole => Some(&mut self.room_agent_role),
            Field::RoomAgentName => Some(&mut self.room_agent_name),
            Field::RoomAgentCapability => Some(&mut self.room_agent_capability),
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
                    Field::SchedulePrompt | Field::RoomMessage | Field::Composer | Field::Handoff
                ),
                |d| d.items_center().overflow_hidden(),
            )
            .when(
                matches!(
                    field,
                    Field::SchedulePrompt | Field::RoomMessage | Field::Composer | Field::Handoff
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
                                | Field::Composer
                                | Field::Handoff
                        ),
                        |d| d.w_full().flex_none(),
                    )
                    .child(gpui::StyledText::new(text).with_highlights(styles)),
            )
            .when(selected, |d| d.child(self.input_target(cx)))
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
            } else if matches!(
                self.field,
                Field::Composer
                    | Field::Handoff
                    | Field::SchedulePrompt
                    | Field::RoomObjective
                    | Field::RoomMessage
                    | Field::WeChatMessage
            ) {
                65536
            } else if matches!(
                self.field,
                Field::RoomSuccess
                    | Field::RoomAgentRole
                    | Field::RoomAgentName
                    | Field::RoomAgentCapability
                    | Field::RoomReviewComment
            ) {
                8192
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
            self.selection = cursor..cursor;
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
        } else if !m.platform && !m.shift && self.picker_key(key, cx) {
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
                && let Some(text) = self
                    .chat()
                    .and_then(|chat| {
                        chat.messages
                            .iter()
                            .rev()
                            .find(|(role, _)| matches!(role.as_str(), "Codex" | "Claude Code"))
                    })
                    .map(|(_, text)| text.clone())
            {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.notice = "已复制最近一条回复".into();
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
                    self.insert("\n", None, false, cx)
                }
                Field::ScheduleName => self.focus(Field::SchedulePrompt),
                Field::SchedulePrompt => self.insert("\n", None, false, cx),
                Field::RoomTitle => self.focus(Field::RoomObjective),
                Field::RoomObjective if m.shift => self.insert("\n", None, false, cx),
                Field::RoomObjective => self.act(Action::RoomCreate, cx),
                Field::RoomMessage if m.shift => self.insert("\n", None, false, cx),
                Field::RoomMessage => self.act(Action::RoomSend, cx),
                Field::GitLensQuery => self.focus(Field::None),
                Field::GitLensHead => self.act(Action::GitLensCompareRun, cx),
                Field::RoomSuccess => self.act(Action::RoomCreate, cx),
                Field::RoomAgentRole => self.focus(Field::RoomAgentName),
                Field::RoomAgentName => self.focus(Field::RoomAgentCapability),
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
                "a" if m.platform => self.selection = 0..value.len(),
                "c" | "x" if m.platform => {
                    if self.field != Field::WeChatCode {
                        cx.write_to_clipboard(ClipboardItem::new_string(value[r].to_owned()));
                    }
                    if key == "x" {
                        self.insert("", None, false, cx)
                    }
                }
                "left" | "right" => {
                    let i = if key == "left" {
                        if m.platform {
                            0
                        } else if !r.is_empty() {
                            r.start
                        } else {
                            prev()
                        }
                    } else if m.platform {
                        value.len()
                    } else if !r.is_empty() {
                        r.end
                    } else {
                        next()
                    };
                    self.selection = i..i;
                    if self.field == Field::Composer {
                        self.complete(cx)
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
        let mut s = self.buffer(self.field).to_owned();
        if !self.marked.is_empty() {
            s.replace_range(self.selected(), &self.marked)
        }
        let a = utf8(&s, r.start);
        let b = utf8(&s, r.end);
        *adjusted = Some(s[..a].encode_utf16().count()..s[..b].encode_utf16().count());
        if self.field == Field::WeChatCode {
            return Some("•".repeat(b.saturating_sub(a)));
        }
        s.get(a..b).map(str::to_owned)
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let r = self.selected();
        let text = self.buffer(self.field);
        let a = text[..r.start].encode_utf16().count();
        let range = if self.marked.is_empty() {
            a..text[..r.end].encode_utf16().count()
        } else {
            let end = a + self.marked.encode_utf16().count();
            end..end
        };
        Some(UTF16Selection {
            range,
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let i = self.buffer(self.field)[..self.selected().start]
            .encode_utf16()
            .count();
        (!self.marked.is_empty()).then(|| i..i + self.marked.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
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
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.gallery.is_some() {
            return;
        }
        self.marked = text[..text.floor_char_boundary(4096)].to_owned();
        w.notify_text_input_changed(&self.focus);
        cx.notify()
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        b: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(b)
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
#[test]
fn ime_splits_only_at_utf8_boundaries() {
    assert_eq!(utf8("中🦀文", 2), 3);
    assert_eq!(utf8("中🦀文", 3), 7);
    assert_eq!(utf8("中🦀文", 100), 10);
}

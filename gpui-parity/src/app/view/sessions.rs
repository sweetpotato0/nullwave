use super::*;
use gpui::{Window, relative, uniform_list};

fn elapsed_time(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!(
            "{}h {:02}m {:02}s",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        ),
    }
}

fn working_line(header: &str, seconds: u64, size: f32) -> Div {
    let elapsed = elapsed_time(seconds);
    row()
        .flex_none()
        .mx(px(20.))
        .py(px(8.))
        .overflow_hidden()
        .font_family(MONO)
        .child(
            div()
                .size(px((size * 0.5).round()))
                .flex_none()
                .rounded_full()
                .bg(rgb(theme_text()))
                .mr(px(size * 0.55)),
        )
        .child(
            label(header.to_owned(), size, theme_muted())
                .flex_none()
                .max_w(relative(0.6))
                .truncate(),
        )
        .child(label(format!(" ({elapsed} • "), size, theme_muted()).flex_none())
        .child(
            label("esc", size, theme_text())
                .font_weight(Weight::BOLD)
                .flex_none(),
        )
        .child(label(" to interrupt)", size, theme_muted()).flex_none())
}

fn composer_hint(
    token: &'static str,
    detail: &'static str,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    action(
        format!("composer-hint-{token}"),
        format!("{token} {detail}"),
        cx,
        move |app, _, cx| app.append_composer_hint(token, cx),
    )
    .h(px(25.))
    .px(px(8.))
    .gap(px(6.))
    .rounded(px(4.))
    .bg(rgb(theme_panel()))
    .border_1()
    .border_color(rgb(theme_edge()))
    .child(label(token, 12., theme_accent()).font_weight(Weight::BOLD))
    .child(label(detail, 10., theme_text()))
}

fn change_counts(added: usize, removed: usize, size: f32) -> Div {
    row()
        .flex_none()
        .gap(px(5.))
        .font_family(MONO)
        .font_weight(Weight::MEDIUM)
        .when(added > 0, |d| {
            d.child(label(format!("+{added}"), size, theme_success()))
        })
        .when(removed > 0, |d| {
            d.child(label(
                format!("−{removed}"),
                size,
                theme_palette().swatches[4],
            ))
        })
}

fn headline_filename(path: &str) -> String {
    path.rsplit('/')
        .next()
        .unwrap_or(path)
        .split(['\n', '\r', '\u{85}', '\u{2028}', '\u{2029}'])
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(512)
        .collect()
}

impl NullwaveApp {
    pub(super) fn activity_preview_view(
        &mut self,
        height: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let preview = self.activity_preview.as_ref()?;
        let op = self
            .project()
            .filter(|p| !p.files)
            .and_then(|p| preview.resolve((p.instance, p.selected?), p.chat()?));
        let Some(op) = op else {
            self.activity_preview = None;
            return None;
        };
        let operations = self
            .project()
            .filter(|p| !p.files)
            .and_then(|p| preview.resolve_all((p.instance, p.selected?), p.chat()?))
            .unwrap_or_else(|| vec![op]);
        let title = sidebar_row::single_line(preview.summary.as_deref().unwrap_or(&op.title));
        let subtitle = if operations.len() > 1 {
            "命令与输出"
        } else {
            op.subtitle()
        };
        let icon = if op.command {
            "terminal"
        } else if op.change {
            "doc.text.magnifyingglass"
        } else {
            "wrench.and.screwdriver"
        };
        let good = theme_palette().swatches[2];
        let bad = theme_palette().swatches[4];
        let tint = if op.change { good } else { theme_accent() };
        let size = self.font_size * 0.86;
        let panel_height = (height - 28.)
            .max(1.)
            .min((height * 0.58).clamp(260., 420.));
        let mut content = col()
            .id(format!("activity-{preview:?}"))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(11.))
            .p(px(12.))
            .whitespace_normal()
            .font_family(self.typography.family())
            .text_size(px(size))
            .line_height(px(self.typography.line(size)));
        let selection = self.chat()?.text_selection.message(usize::MAX);
        if operations.len() > 1
            && let Some(summary) = &preview.summary
        {
            content = content.child(label(summary.clone(), size * 0.86, theme_accent()));
        }
        if operations.len() > 1 {
            let value = chat::grouped_preview_text(&operations, chat::GROUPED_PREVIEW_LIMIT);
            if !value.is_empty() {
                content = content.child(selection.plain(
                    div().flex_none().w_full().text_color(rgb(theme_text())),
                    0,
                    &value,
                    cx,
                ));
            }
        } else {
            let detail_offset = op.input.len() + 1;
            for (offset, value, color) in [
                (0, &op.input, theme_accent()),
                (detail_offset, &op.detail, theme_text()),
            ] {
                if !value.is_empty() {
                    let line = div().flex_none().w_full().text_color(rgb(color));
                    if offset == detail_offset && !op.syntax.is_empty() {
                        let syntax =
                            syntax::within(&op.syntax, offset..offset.saturating_add(value.len()))
                                .map(|(range, role)| (range, reading::token_style(role)));
                        let styled = gpui::StyledText::new(value.clone()).with_highlights(
                            gpui::combine_highlights(syntax, selection.highlight(offset, value)),
                        );
                        content = content.child(
                            selection
                                .track(line.font_family(MONO), offset, styled.layout(), 0., cx)
                                .child(styled),
                        );
                    } else {
                        content = content.child(selection.plain(line, offset, value, cx));
                    }
                }
            }
        }
        if op.input.is_empty() && op.detail.is_empty() {
            content = content.child(label(
                if op.running {
                    "等待输出…"
                } else {
                    "无输出"
                },
                size,
                theme_muted(),
            ));
        }
        let (status, ink) = if let Some(code) = op.exit_code {
            (format!("退出码 {code}"), if code == 0 { good } else { bad })
        } else if op.declined {
            ("已拒绝".into(), AMBER)
        } else if op.interrupted {
            ("已中断".into(), AMBER)
        } else if op.failed {
            ("调用失败".into(), bad)
        } else if op.running {
            ("执行中…".into(), theme_accent())
        } else {
            (String::new(), theme_muted())
        };
        let dismiss = |app: &mut NullwaveApp, _: &mut Window, _: &mut Context<Self>| {
            app.activity_preview = None
        };
        let footer = row()
            .h(px(42.))
            .flex_none()
            .px(px(11.))
            .gap(px(9.))
            .border_t_1()
            .border_color(rgb(theme_edge()))
            .child(label(status, 12., ink))
            .when_some(op.duration_ms, |d, ms| {
                d.child(label(
                    format!("{:.2} 秒", ms as f64 / 1000.),
                    11.,
                    theme_muted(),
                ))
            })
            .child(div().flex_1())
            .child(chip("关闭", cx, dismiss).bg(rgb(theme_raised())));
        let header = row()
            .h(px(47.))
            .flex_none()
            .gap(px(8.))
            .px(px(12.))
            .border_b_1()
            .border_color(rgb(theme_edge()))
            .child(self.symbol(icon, 14, tint, 16., window))
            .child(
                col()
                    .flex_1()
                    .gap(px(2.))
                    .font_family(MONO)
                    .child(label(title, 11., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(subtitle, 10., theme_muted())),
            )
            .child(
                action("close-activity-preview", "关闭预览", cx, dismiss)
                    .size(px(24.))
                    .child(self.symbol("xmark", 12, theme_muted(), 14., window)),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000029))
                .child(div().absolute().inset_0().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        app.activity_preview = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .child(
                    col()
                        .absolute()
                        .occlude()
                        .top(px(14.))
                        .w_full()
                        .h(px(panel_height))
                        .rounded(px(12.))
                        .overflow_hidden()
                        .bg(rgb(theme_panel()))
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .shadow(vec![
                            gpui::BoxShadow::new(px(0.), px(8.), rgba(0x0000005c).into())
                                .blur_radius(px(18.)),
                        ])
                        .child(header)
                        .child(content)
                        .child(footer),
                ),
        )
    }

    // Only the visible part of an unfinished or over-budget document is
    // laid out. Share the finished result across fragments of the same reply.
    fn markdown_document(
        &mut self,
        id: Uuid,
        index: usize,
        cx: &Context<Self>,
    ) -> Option<Arc<markdown::Reading>> {
        let project = self.project_mut().filter(|p| p.selected == Some(id))?;
        let owner = project.instance;
        let chat = project.chat_mut()?;
        let (role, _) = chat.messages.get(index)?;
        if !matches!(role.as_str(), "你" | "Codex" | "Claude Code") {
            return None;
        }
        let source = chat.message_body(index);
        if source.len() <= markdown::MAX_RENDERED_LINE_BYTES {
            return chat.markdown(index, source);
        }
        if let Some(parsed) = chat.transcript.parsed(index) {
            return parsed;
        }
        if chat.stream_open && index + 1 == chat.messages.len() {
            return None;
        }
        let request = chat.transcript.begin(index)?;
        let source = chat.message_body(index).to_owned();
        let cancel = request.clone();
        let task = cx.background_spawn(async move {
            let doc = markdown::Reading::parse_reply(&source, &|| cancel.load(Ordering::Acquire))
                .map(Arc::new);
            let cost = doc.as_ref().map_or(0, |d| d.memory_cost());
            (doc, cost)
        });
        cx.spawn(async move |app, cx| {
            let (doc, cost) = task.await;
            let _ = app.update(cx, |app, cx| {
                let active = app.active_owner() == Some((owner, id));
                if let Some(Slot {
                    kind: Kind::Chat(chat),
                    ..
                }) = app
                    .projects
                    .iter_mut()
                    .find(|p| p.instance == owner)
                    .and_then(|p| p.slot_mut(id))
                    && chat.finish_markdown(index, &request, doc, cost)
                    && active
                {
                    cx.notify();
                }
            });
        })
        .detach();
        None
    }

    pub(super) fn console(
        &mut self,
        id: Uuid,
        width: f32,
        height: f32,
        split: bool,
        cx: &Context<Self>,
    ) -> Div {
        let font = self.font_size;
        let line = self.typography.line(font);
        let mut face = gpui::font(self.typography.family());
        face.weight = self.typography.font_weight();
        let system = cx.text_system();
        let advance = system
            .ch_advance(system.resolve_font(&face), px(font))
            .map(f32::from)
            .unwrap_or(font * 0.605)
            .max(1.);
        let focused = self.field == Field::Terminal(id);
        let mut body = col()
            .size_full()
            .bg(rgb(theme_base()))
            .p(px(10.))
            .font_family(self.typography.family())
            .font_weight(self.typography.font_weight())
            .text_size(px(font))
            .line_height(px(line))
            .overflow_hidden();
        let Some(t) = self.terminal_mut(id) else {
            return body.justify_center().items_center().child(
                chip("启动终端", cx, move |a, _, cx| a.activate(id, cx)).bg(rgb(theme_raised())),
            );
        };
        let exit = t.exit.clone();
        let head = if split || exit.is_some() { 28. } else { 0. };
        t.resize(
            ((height - 20. - head) / line) as u16,
            ((width - 20.) / advance) as u16,
        );
        let lines = t.lines(focused);
        if split || exit.is_some() {
            let mut header = row()
                .w_full()
                .h(px(head))
                .flex_none()
                .gap(px(8.))
                .child(label(
                    if split { "分屏终端" } else { "终端" },
                    11.,
                    theme_muted(),
                ));
            if let Some(reason) = exit {
                header = header.child(label(reason, 11., AMBER)).child(chip(
                    "重新启动",
                    cx,
                    move |a, _, cx| {
                        if let Some(Slot {
                            kind: Kind::Cli(_, term),
                            ..
                        }) = a.project_mut().and_then(|p| p.slot_mut(id))
                        {
                            *term = None;
                        }
                        a.activate(id, cx);
                    },
                ));
            }
            if split {
                header = header
                    .child(div().flex_1())
                    .child(button("收起分屏", Action::Split, cx).child("⌄"));
            }
            body = body.child(header);
        }
        let mut content = col()
            .relative()
            .flex_1()
            .overflow_hidden()
            .cursor_text()
            .whitespace_nowrap()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |a, _, win, cx| {
                    a.focus(Field::Terminal(id));
                    win.focus(&a.focus, cx);
                    cx.notify();
                }),
            )
            .on_scroll(cx.listener(move |a, event: &gpui::ScrollEvent, _, cx| {
                let amount = match event.delta {
                    gpui::ScrollDelta::Pixels(p) => f32::from(p.y) / line,
                    gpui::ScrollDelta::Lines(p) => p.y,
                };
                if amount != 0.
                    && let Some(t) = a.terminal_mut(id)
                {
                    t.scroll((amount.abs().ceil() * amount.signum()) as isize);
                    cx.notify();
                    cx.stop_propagation()
                }
            }));
        for text in lines {
            content = content.child(div().flex_none().h(px(line)).child(text));
        }
        if focused {
            content = content.child(self.input_target(cx));
            if !self.marked.is_empty() {
                content = content.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .bg(rgb(theme_raised()))
                        .text_color(rgb(theme_accent()))
                        .child(self.marked.clone()),
                )
            }
        }
        body.child(content)
    }
    pub(super) fn composer(&self, first: bool, busy: bool, cx: &Context<NullwaveApp>) -> Div {
        let Some(chat) = self.chat() else {
            return col();
        };
        let mut frame = col()
            .relative()
            .flex_none()
            .mx(px(14.))
            .px(px(12.))
            .py(px(5.))
            .gap(px(6.))
            .rounded(px(11.))
            .bg(rgb(theme_panel()))
            .border_1()
            .border_color(rgb(
                if self.field == Field::Composer && self.panel.is_none() {
                    theme_accent()
                } else {
                    theme_edge()
                },
            ));
        if let Some(project) = self.project() {
            let path = project.session_root().clone();
            let is_worktree = path != project.root;
            let full_path = path.display().to_string();
            let display = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(&full_path)
                .to_owned();
            let worktree_hint = if busy {
                "运行中不可切换"
            } else if chat.id.is_some() {
                "新建会话后可切换"
            } else {
                "可点选切换"
            };
            frame = frame.child(
                row()
                    .w_full()
                    .h(px(27.))
                    .gap(px(8.))
                    .child(label("工作目录", 11.5, theme_muted()))
                    .child(
                        action(
                            "session-worktree-context",
                            format!("选择会话工作目录 · {full_path}"),
                            cx,
                            |app, _, cx| {
                                app.focus(Field::Composer);
                                app.choose_worktree(cx);
                            },
                        )
                        .h(px(24.))
                        .gap(px(6.))
                        .px(px(9.))
                        .rounded_full()
                        .bg(theme_tint(
                            if is_worktree {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                            17,
                        ))
                        .child(label(
                            if is_worktree {
                                "工作树"
                            } else {
                                "项目目录"
                            },
                            11.5,
                            if is_worktree {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                        ))
                        .child(label(display, 11., theme_text()).max_w(px(360.))),
                    )
                    .child(div().flex_1())
                    .child(label(worktree_hint, 10.5, theme_muted())),
            );
        }
        if !chat.images.is_empty() {
            let group: Arc<[chat::Attachment]> = chat.images.as_slice().into();
            let mut images = row()
                .id("draft-images")
                .gap(px(8.))
                .px(px(5.))
                .pt(px(3.))
                .overflow_x_scroll();
            for (index, image) in chat.images.iter().enumerate() {
                images = images.child(
                    col()
                        .relative()
                        .size(px(62.))
                        .flex_none()
                        .rounded(px(7.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .child(image_gallery::tile(
                            group.clone(),
                            index,
                            format!("draft-image-{index}"),
                            true,
                            false,
                            cx,
                        ))
                        .child(
                            action(
                                ("remove-composer-image", index),
                                format!("移除图片 {}", image.name),
                                cx,
                                move |app, _, cx| {
                                    app.remove_image(index);
                                    cx.notify()
                                },
                            )
                            .absolute()
                            .top(px(2.))
                            .right(px(2.))
                            .size(px(20.))
                            .rounded_full()
                            .bg(theme_tint(theme_base(), 219))
                            .child(label("×", 14., theme_text())),
                        ),
                );
            }
            frame = frame.child(images);
        }
        let attachment = action(
            "attach-session-image",
            "添加图片或截图",
            cx,
            |app, _, cx| {
                app.composer_image_menu = !app.composer_image_menu;
                cx.notify();
            },
        )
        .size(px(27.))
        .rounded_full()
        .child(label("⊕", 16., theme_accent()));
        frame = frame.child(
            row()
                .min_h(px(63.))
                .flex_none()
                .gap(px(3.))
                .text_size(px(self.font_size))
                .line_height(px(self.typography.line(self.font_size)))
                .font_family(self.typography.family())
                .font_weight(self.typography.font_weight())
                .child(attachment)
                .child(
                    label("❯", self.font_size, theme_accent())
                        .font_weight(Weight::BOLD)
                        .flex_none(),
                )
                .child(self.composer_input("输入消息，@ 引用文件，/ 选择命令", cx))
                .when(busy, |d| {
                    d.child(
                        action("stop-session", "停止当前回合", cx, |app, _, cx| {
                            app.chat_request(Some(Request::Stop), cx)
                        })
                        .h(px(23.))
                        .px(px(7.))
                        .gap(px(4.))
                        .rounded(px(5.))
                        .bg(rgb(theme_raised()))
                        .text_color(rgb(AMBER))
                        .child(label("■", 8., AMBER))
                        .child(label("停止", 10., theme_text())),
                    )
                })
                .when(
                    busy && chat.agent == schedule::Agent::Codex
                        && chat.turn.is_some()
                        && (!chat.draft.trim().is_empty() || !chat.images.is_empty()),
                    |d| {
                        d.child(
                            action(
                                "queue-session",
                                "Tab 排队到后续回合",
                                cx,
                                |app, _, cx| app.submit_composer(true, cx),
                            )
                            .size(px(26.))
                            .child(label("＋", 15., theme_muted())),
                        )
                    },
                )
                .when(
                    (!busy && (!chat.draft.trim().is_empty() || !chat.images.is_empty()))
                        || (busy
                            && chat.agent == schedule::Agent::Codex
                            && chat.turn.is_some()
                            && (!chat.draft.trim().is_empty() || !chat.images.is_empty())),
                    |d| {
                        d.child(
                            action(
                                "send-session",
                                if busy {
                                    "补充到当前回合"
                                } else {
                                    "发送消息"
                                },
                                cx,
                                |app, _, cx| app.submit_composer(false, cx),
                            )
                            .size(px(29.))
                            .rounded(px(5.))
                            .bg(rgb(if busy { theme_raised() } else { theme_accent() }))
                            .text_color(rgb(if busy { theme_muted() } else { theme_base() }))
                            .child(if busy { "↵" } else { "↑" }),
                        )
                    },
                ),
        );
        if chat.preparing {
            frame = frame.child(label("正在准备图片…", 10., theme_muted()))
        }
        if self.composer_image_menu {
            frame = frame.child(
                col()
                    .absolute()
                    .left(px(8.))
                    .bottom(px(52.))
                    .w(px(210.))
                    .gap(px(3.))
                    .p(px(6.))
                    .rounded(px(9.))
                    .occlude()
                    .bg(rgb(theme_raised()))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .shadow_lg()
                    .child(chip("截取屏幕选区…", cx, |app, _, cx| {
                        app.composer_image_menu = false;
                        app.capture_image(cx);
                    }))
                    .child(chip("选择图片…", cx, |app, _, cx| {
                        app.composer_image_menu = false;
                        app.choose_images(cx);
                    }))
                    .child(chip("从剪贴板粘贴图片", cx, |app, _, cx| {
                        if !app.paste_image(cx) {
                            app.notice = "剪贴板中没有可用图片".into();
                        }
                        app.composer_image_menu = false;
                        cx.notify();
                    })),
            );
        }
        if first {
            frame = frame.child(
                row()
                    .gap(px(6.))
                    .child(composer_hint("/", "查看命令", cx))
                    .child(composer_hint("@", "引用文件", cx))
                    .child(composer_hint("$", "选择技能", cx)),
            );
        }
        if self.composer_active()
            && let Some(id) = self.picker.owner
        {
            let rows = self.picker.rows.clone();
            let count = rows.len();
            let selected = self.picker.selected;
            let waiting = self.picker_waiting();
            let token = self.picker.token.clone();
            let is_mention = token.as_ref().is_some_and(|t| t.kind == '@');
            let is_slash = token.as_ref().is_some_and(|t| t.kind == '/');
            let menu_size = self.font_size * if is_mention { 0.84 } else { 0.92 };
            let line_height = self.typography.line(menu_size).max(18.);
            let arrow_width = self.font_size * 1.25;
            let name_width = self.font_size * if is_slash { 9. } else { 16. };
            let menu_font = self.typography.family();
            let entity = cx.weak_entity();
            let list_token = token.clone();
            let list = uniform_list("composer-suggestions", rows.len(), move |range, _, _| {
                range
                    .map(|index| {
                        let item = &rows[index];
                        let app = entity.clone();
                        let query = list_token.clone();
                        let expected = item.clone();
                        let name = item.name.clone();
                        let detail = item.detail.clone();
                        row()
                            .id(gpui::SharedString::from(format!(
                                "composer-row-{index}-{name}"
                            )))
                            .role(Role::Button)
                            .aria_label(format!("{name} · {detail}"))
                            .w_full()
                            .min_w_0()
                            .h(px(line_height))
                            .font_family(menu_font.clone())
                            .cursor_pointer()
                            .when(index == selected, |d| d.bg(rgb(0x47A8FF)))
                            .on_click(move |_, window, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    window.focus(&app.focus, cx);
                                    if app.picker.owner == Some(id)
                                        && app.picker.token == query
                                        && app.picker.rows.get(index).is_some_and(|r| {
                                            r.name == expected.name && r.detail == expected.detail
                                        })
                                    {
                                        app.accept_choice(index, cx);
                                        window.notify_text_input_changed(&app.focus);
                                        window.notify_text_selection_changed(&app.focus);
                                    }
                                    cx.notify()
                                });
                            })
                            .child(
                                label(
                                    if index == selected { "›" } else { " " },
                                    menu_size,
                                    if index == selected {
                                        0x000000
                                    } else {
                                        0xffffff
                                    },
                                )
                                .w(px(arrow_width))
                                .text_center(),
                            )
                            .child(
                                label(
                                    name,
                                    menu_size,
                                    if index == selected {
                                        0x000000
                                    } else if list_token.as_ref().is_some_and(|t| t.kind == '/') {
                                        0xffffff
                                    } else {
                                        0x47A8FF
                                    },
                                )
                                .w(px(name_width))
                                .max_w(relative(if is_mention { 0.24 } else { 0.28 }))
                                .min_w_0()
                                .text_ellipsis_start(),
                            )
                            .child(
                                label(
                                    detail,
                                    menu_size,
                                    if index == selected {
                                        0x000000
                                    } else {
                                        0x9E9E9E
                                    },
                                )
                                .flex_1()
                                .min_w_0()
                                .text_ellipsis(),
                            )
                    })
                    .collect::<Vec<_>>()
            })
            .w_full()
            .flex_none()
            .h(px(line_height * count.min(8) as f32))
            .track_scroll(&self.picker.scroll);
            let mut picker = col()
                .id("composer-suggestion-picker")
                .flex_none()
                .w_full()
                .font_family(self.typography.family())
                .bg(rgb(0x272934))
                .overflow_hidden();
            if is_mention {
                picker = picker
                    .child(
                        label("Mentions", menu_size, 0xffffff)
                            .font_weight(Weight::BOLD)
                            .px(px(14.)),
                    )
                    .child(
                        label(
                            "Files, directories, plugins, skills and tasks",
                            menu_size,
                            0x9e9e9e,
                        )
                        .px(px(14.)),
                    );
            } else if !self.picker.title.is_empty() {
                picker = picker.child(
                    label(self.picker.title.clone(), menu_size, 0xffffff)
                        .px(px(8.))
                        .py(px(3.))
                        .font_weight(Weight::BOLD)
                        .flex_none(),
                );
            } else if !is_slash {
                picker = picker.child(
                    label("Skills", menu_size, 0xffffff)
                        .font_weight(Weight::BOLD)
                        .px(px(8.))
                        .pb(px(3.)),
                );
            }
            if is_mention {
                let mut filters = row().flex_none().gap(px(12.)).px(px(14.)).py(px(9.));
                for (index, title) in ["All Results", "Filesystem Only", "Skills"]
                    .into_iter()
                    .enumerate()
                {
                    let active = self.picker.filter == index;
                    filters = filters.child(
                        action(("composer-filter", index), title, cx, move |a, _, _| {
                            a.filter_picker(index)
                        })
                        .px(px(4.))
                        .rounded(px(2.))
                        .when(active, |d| d.bg(theme_highlight(46)))
                        .child(label(
                            title,
                            11.,
                            if active { 0xffffff } else { 0x9e9e9e },
                        )),
                    );
                }
                picker = picker.child(filters);
                let query = token
                    .as_ref()
                    .map(|token| token.query.as_str())
                    .filter(|query| !query.is_empty())
                    .unwrap_or("Type to search mentions");
                picker = picker.child(label(query, menu_size, 0x9e9e9e).px(px(14.)).pb(px(8.)));
            }
            if count == 0 || waiting || !self.picker.problem.is_empty() {
                let message = if waiting {
                    "正在查找…"
                } else if !self.picker.problem.is_empty() {
                    self.picker.problem.as_str()
                } else {
                    "没有匹配结果"
                };
                picker = picker.child(
                    label(message, menu_size, 0x9E9E9E)
                        .px(px(10.))
                        .h(px(line_height))
                        .flex_none(),
                );
            }
            if count > 0 {
                picker = picker.child(list);
            }
            if is_mention {
                picker = picker.child(
                    label(
                        "enter/tab insert · esc close · ↑/↓ select · ←/→ filter",
                        menu_size,
                        0x9e9e9e,
                    )
                    .px(px(14.))
                    .py(px(3.)),
                );
            }
            return col().flex_none().w_full().child(picker).child(frame);
        }
        frame
    }
    fn work_row(&mut self, id: Uuid, index: usize, window: &mut Window, cx: &Context<Self>) -> Div {
        let size = self.font_size;
        let Some(chat) = self
            .projects
            .get(self.current.unwrap())
            .and_then(Project::chat)
        else {
            return div();
        };
        let Some(group) = chat.work.get(&index) else {
            return div();
        };
        let expanded = chat.expanded.contains(&index);
        let selection = chat.text_selection.message(index);
        let mut offset = 0;
        // Keep the activity summary on one baseline.  Long tool sequences are
        // clipped inside the row and remain available in the disclosure body.
        let mut summary = row()
            .flex_1()
            .min_w_0()
            .h(px((size * 1.45).ceil()))
            .overflow_hidden()
            .whitespace_nowrap()
            .gap_x(px(10.));
        for &(symbol, ref text) in &group.segments {
            let ink = match symbol {
                _ if group.running => theme_accent(),
                "exclamationmark.circle" | "pencil.line" | "arrow.left.arrow.right" => {
                    theme_palette().swatches[4]
                }
                "stop.circle" | "folder" | "trash" => AMBER,
                "book.closed" | "person.2" | "photo" | "doc.badge.plus" => {
                    theme_palette().swatches[2]
                }
                "rectangle.compress.vertical" | "list.bullet" => theme_muted(),
                _ => theme_accent(),
            };
            summary = summary.child(
                row()
                    .gap(px(4.))
                    .child(self.art.element(
                        Art::Symbol(symbol, size.round() as u8, ink),
                        size,
                        size,
                        window,
                    ))
                    .child(
                        selection.plain(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(size))
                                .line_height(px((size * 1.22).ceil()))
                                .text_color(rgb(if group.running { ink } else { theme_muted() }))
                                .font_family(self.typography.family()),
                            offset,
                            text,
                            cx,
                        ),
                    ),
            );
            offset += text.len() + " · ".len();
        }
        offset = offset.saturating_sub(" · ".len());
        let mut body = col().w_full().px(px(3.)).gap(px(6.)).child(
            action(
                format!("work-{id}-{index}"),
                chat.messages[index].1.clone(),
                cx,
                move |app, _, _| {
                    if let Some(c) = app
                        .project_mut()
                        .filter(|p| p.selected == Some(id))
                        .and_then(Project::chat_mut)
                        && c.work.contains_key(&index)
                        && !c.text_selection.active()
                    {
                        if !c.expanded.insert(index) {
                            c.expanded.remove(&index);
                        }
                        c.remeasure_message(index);
                    }
                },
            )
            .aria_expanded(expanded)
            .justify_start()
            .gap(px(8.))
            .h(px((size * 1.55).ceil()))
            .overflow_hidden()
            .child(summary)
            .when(group.failed, |d| {
                d.child(self.art.element(
                    Art::Symbol(
                        "exclamationmark.circle",
                        size.round() as u8,
                        theme_palette().swatches[4],
                    ),
                    size,
                    size,
                    window,
                ))
            })
            .child(self.art.element(
                Art::Symbol(
                    if expanded {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    },
                    (size * 0.68) as u8,
                    theme_muted(),
                ),
                12.,
                12.,
                window,
            )),
        );
        if expanded {
            let mut details = col()
                .ml(px(size * 0.5))
                .pl(px(size * 1.4))
                .border_l_1()
                .border_color(rgb(theme_edge()))
                .gap(px(6.));
            let owner = self.active_owner().unwrap();
            let mut rows_by_operation: std::collections::HashMap<usize, Vec<chat::DetailLabel>> =
                std::collections::HashMap::new();
            for row in group.detail_rows() {
                rows_by_operation
                    .entry(row.operation)
                    .or_default()
                    .push(row);
            }
            let mut operations = group
                .items
                .iter()
                .enumerate()
                .filter(|(_, op)| !op.hidden)
                .peekable();
            while let Some((j, op)) = operations.next() {
                if !op.images.is_empty() {
                    let mut urls = op.images.clone();
                    let photo = op.symbol() == "photo";
                    if photo {
                        while operations.peek().is_some_and(|(_, next)| {
                            next.symbol() == "photo"
                                && !next.images.is_empty()
                                && urls.len() + next.images.len() <= 16
                        }) {
                            urls.extend(operations.next().unwrap().1.images.iter().cloned());
                        }
                    }
                    details = details.child(image_gallery::referenced(
                        self,
                        &urls,
                        format!("work-images-{id}-{index}-{j}"),
                        true,
                        false,
                        false,
                        cx,
                    ));
                    if photo {
                        continue;
                    }
                }
                let ink = if op.failed {
                    theme_palette().swatches[4]
                } else if op.running {
                    theme_accent()
                } else if op.interrupted {
                    AMBER
                } else {
                    theme_muted()
                };
                if op.change && !op.file_changes().is_empty() {
                    let title = op
                        .labels()
                        .first()
                        .map_or_else(String::new, |entry| entry.1.clone());
                    let target = op.preview(owner);
                    let copy_target = target.clone();
                    let start = offset + 1;
                    offset = start + title.len();
                    let status = op.label();
                    let mut cursor = start;
                    let font_family = self.typography.family().to_owned();
                    let part = |text: &str, position: usize, color: u32| {
                        selection.plain(
                            div()
                                .flex_none()
                                .whitespace_nowrap()
                                .text_size(px(size * 0.9))
                                .line_height(px((size * 0.9 * 1.22).ceil()))
                                .text_color(rgb(color))
                                .font_family(font_family.as_str()),
                            position,
                            text,
                            cx,
                        )
                    };
                    let mut line = row()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .gap_x(px(0.))
                        .child(part(&status, cursor, ink));
                    cursor += status.len();
                    for (path, counts) in op.file_changes() {
                        let separator = " · ";
                        if cursor + separator.len() > start + title.len() {
                            break;
                        }
                        line = line.child(part(separator, cursor, ink));
                        cursor += separator.len();
                        let name = headline_filename(path);
                        if cursor + name.len() > start + title.len() {
                            break;
                        }
                        line = line.child(part(&name, cursor, theme_muted()));
                        cursor += name.len();
                        if counts.added > 0 {
                            let added = format!(" +{}", counts.added);
                            if cursor + added.len() > start + title.len() {
                                break;
                            }
                            line = line.child(part(&added, cursor, theme_success()));
                            cursor += added.len();
                        }
                        if counts.removed > 0 {
                            let removed = format!(
                                "{}−{}",
                                if counts.added > 0 { ", " } else { " " },
                                counts.removed
                            );
                            if cursor + removed.len() > start + title.len() {
                                break;
                            }
                            line = line.child(part(&removed, cursor, theme_palette().swatches[4]));
                            cursor += removed.len();
                        }
                    }
                    if let Some(rest) = title.get(cursor.saturating_sub(start)..)
                        && !rest.is_empty()
                    {
                        line = line.child(part(rest, cursor, theme_muted()));
                    }
                    details = details.child(
                        action(
                            format!("preview-operation-{id}-{index}-{j}-files"),
                            title.clone(),
                            cx,
                            move |app, _, _| {
                                if app.active_owner() == Some(owner)
                                    && !app.chat().is_some_and(|c| c.text_selection.active())
                                {
                                    app.activity_preview = Some(target.clone());
                                }
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |app, _, window, cx| {
                                if let Some(current) =
                                    app.chat().and_then(|chat| copy_target.resolve(owner, chat))
                                {
                                    let Some((_, summary)) = current.labels().into_iter().next()
                                    else {
                                        return;
                                    };
                                    let mut labels = vec!["复制活动摘要".to_owned()];
                                    let mut values = vec![summary];
                                    if !current.input.is_empty() {
                                        labels.push("复制参数".into());
                                        values.push(current.input.clone());
                                    }
                                    if !current.detail.is_empty() {
                                        labels.push("复制输出".into());
                                        values.push(current.detail.clone());
                                    }
                                    app.popup_options(
                                        window,
                                        cx,
                                        usize::MAX,
                                        labels,
                                        move |_, i, cx| {
                                            if let Some(value) = values.get(i) {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    value.clone(),
                                                ));
                                            }
                                        },
                                    );
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .w_full()
                        .justify_start()
                        .gap(px(8.))
                        .child(self.art.element(
                            Art::Symbol(op.symbol(), (size * 0.9).round() as u8, ink),
                            size * 0.9,
                            size * 0.9,
                            window,
                        ))
                        .child(line),
                    );
                    continue;
                }
                let rows = rows_by_operation.remove(&j).unwrap_or_default();
                for row in rows {
                    let sources = row
                        .operations
                        .iter()
                        .filter_map(|index| group.items.get(*index))
                        .collect::<Vec<_>>();
                    let target = chat::Operation::preview_many(owner, &sources, row.title.clone());
                    let icon = row.icon;
                    let title = row.title.clone();
                    let lines = if row.operations.len() == 1 {
                        sources
                            .first()
                            .and_then(|source| source.change_lines(row.label))
                    } else {
                        None
                    };
                    let start = offset + 1;
                    offset = start + title.len();
                    let copy_target = target.clone();
                    let copy_summary = title.clone();
                    details = details.child(
                        action(
                            format!("preview-operation-{id}-{index}-{j}-{}", row.label),
                            title.clone(),
                            cx,
                            move |app, _, _| {
                                if app.active_owner() == Some(owner)
                                    && !app.chat().is_some_and(|c| c.text_selection.active())
                                {
                                    app.activity_preview = Some(target.clone());
                                }
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |app, _, window, cx| {
                                if let Some(current) = app
                                    .chat()
                                    .and_then(|chat| copy_target.resolve_all(owner, chat))
                                {
                                    let mut labels = vec!["复制活动摘要".to_owned()];
                                    let mut values = vec![copy_summary.clone()];
                                    let input = if current.len() > 1 {
                                        chat::grouped_field(
                                            &current,
                                            false,
                                            chat::GROUPED_COPY_LIMIT,
                                        )
                                    } else {
                                        current[0].input.clone()
                                    };
                                    if !input.is_empty() {
                                        labels.push(
                                            if current.iter().any(|op| op.command) {
                                                "复制命令"
                                            } else {
                                                "复制参数"
                                            }
                                            .into(),
                                        );
                                        values.push(input);
                                    }
                                    let output = if current.len() > 1 {
                                        chat::grouped_field(
                                            &current,
                                            true,
                                            chat::GROUPED_COPY_LIMIT,
                                        )
                                    } else {
                                        current[0].detail.clone()
                                    };
                                    if !output.is_empty() {
                                        labels.push("复制输出".into());
                                        values.push(output);
                                    }
                                    app.popup_options(
                                        window,
                                        cx,
                                        usize::MAX,
                                        labels,
                                        move |_, index, cx| {
                                            if let Some(value) = values.get(index) {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    value.clone(),
                                                ));
                                            }
                                        },
                                    );
                                }
                                cx.stop_propagation();
                            }),
                        )
                        .w_full()
                        .justify_start()
                        .gap(px(8.))
                        .child(self.art.element(
                            Art::Symbol(icon, (size * 0.9).round() as u8, ink),
                            size * 0.9,
                            size * 0.9,
                            window,
                        ))
                        .child(
                            selection.plain(
                                div()
                                    .text_size(px(size * 0.9))
                                    .line_height(px((size * 0.9 * 1.22).ceil()))
                                    .text_color(rgb(ink))
                                    .font_family(self.typography.family())
                                    .min_w_0()
                                    .when(lines.is_none(), |d| d.flex_1())
                                    .when(lines.is_some(), |d| d.max_w(relative(0.58)))
                                    .when(op.command, |d| d.whitespace_normal())
                                    .when(!op.command, |d| d.truncate()),
                                start,
                                &title,
                                cx,
                            ),
                        )
                        .when_some(lines, |d, n| {
                            d.child(change_counts(n.added, n.removed, (size * 0.86).max(12.)))
                        }),
                    );
                }
            }
            body = body.child(details);
        }
        body
    }
    fn transcript_row(
        &mut self,
        id: Uuid,
        item: usize,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(fragment) = self.chat().and_then(|c| c.fragment(item)) else {
            return div();
        };
        let index = fragment.message;
        let first = fragment.part == 0;
        let last = fragment.part + 1 == fragment.count;
        let document = self.markdown_document(id, index, cx);
        let Some(chat) = self
            .project()
            .filter(|p| p.selected == Some(id))
            .and_then(Project::chat)
        else {
            return div();
        };
        let Some((role, _)) = chat.messages.get(index) else {
            return div();
        };
        let spacing = (self.font_size * (0.6 + self.typography.height - 1.)).max(8.);
        let frame = col()
            .w_full()
            .px(px(20.))
            .when(first, |d| d.pt(px(if index == 0 { 18. } else { spacing })))
            .when(last && index + 1 == chat.messages.len(), |d| {
                d.pb(px(18. + spacing))
            });
        let frame = frame.when(index == 0 && first && chat.history_trimmed, |d| {
            d.child(label(
                "已达到会话内存上限，仅显示最近的记录",
                11.,
                theme_muted(),
            ))
        });
        if chat.work.contains_key(&index) {
            return frame.child(self.work_row(id, index, window, cx));
        }
        let user = role == "你";
        let attachments = chat
            .source_parts
            .get(&index)
            .map_or(&[][..], |s| s.images.as_slice());
        let body = chat.message_body(index);
        let selection = chat.text_selection.message(index);
        let content = if let Some(data) = document {
            let lines = fragment.lines(&data);
            let reader = reading::Reader {
                selection: Some(selection),
                data,
                app: cx.weak_entity(),
                style: self.typography.clone(),
                size: self.font_size,
                wrap: true,
                file: false,
                inspector: false,
                hit: None,
            };
            col()
                .w_full()
                .children(lines.map(|line| reader.row(line, self, cx)))
        } else {
            selection.plain(
                div().w_full().whitespace_normal(),
                fragment.offset(body),
                fragment.raw(body),
                cx,
            )
        };
        let mut message = if user {
            row()
                .flex_none()
                .w_full()
                .items_start()
                .gap(px(8.))
                .px(px(12.))
                .when(first, |d| {
                    d.pt(px((self.font_size * 0.62 - 1.).max(0.)))
                        .rounded_t(px(10.))
                        .border_t_1()
                })
                .when(last, |d| {
                    d.pb(px((self.font_size * 0.62 - 1.).max(0.)))
                        .rounded_b(px(10.))
                        .border_b_1()
                })
                .bg(rgb(theme_raised()))
                .border_l_1()
                .border_r_1()
                .border_color(preferences::surface_ink(theme_accent(), 0.30))
        } else {
            row()
                .flex_none()
                .w_full()
                .items_start()
                .gap(px(7.))
                .pl(px(2.))
                .pr(px(9.))
        };
        let mark = if !user && role != "命令" {
            let size = (self.font_size * 0.42).round();
            div()
                .flex_none()
                .size(px(size))
                .rounded_full()
                .mt(px((self.typography.line(self.font_size) - size) * 0.5))
                .bg(rgb(if role == "错误" {
                    0xf87171
                } else if matches!(role.as_str(), "Codex" | "Claude Code") {
                    theme_palette().swatches[2]
                } else {
                    theme_muted()
                }))
        } else {
            label(
                if user { "›" } else { "⌘" },
                self.font_size * 1.12,
                if role == "错误" {
                    0xf87171
                } else if user {
                    theme_accent()
                } else if role == "命令" {
                    AMBER
                } else {
                    theme_accent()
                },
            )
            .line_height(px(self.typography.line(self.font_size)))
        };
        message = message
            .child(mark.when(!first, |d| d.invisible()))
            .when(!user && role != "Codex", |d| {
                d.child(label(role.clone(), 10., theme_muted()).when(!first, |d| d.invisible()))
            })
            .child(
                col()
                    .id(("message-body", item))
                    .gap(px(6.))
                    .flex_1()
                    .min_w_0()
                    .font_family(self.typography.family())
                    .font_weight(self.typography.font_weight())
                    .text_size(px(self.font_size))
                    .line_height(px(self.typography.line(self.font_size)))
                    .when(role == "命令", |d| {
                        d.p(px(9.)).bg(rgb(theme_panel())).rounded(px(6.))
                    })
                    .when(first && !attachments.is_empty(), |d| {
                        d.child(image_gallery::strip(attachments, index, cx))
                    })
                    .when_some(
                        chat.source_parts
                            .get(&index)
                            .filter(|s| first && !s.local_images.is_empty()),
                        |d, parts| {
                            d.child(image_gallery::referenced(
                                self,
                                &parts.local_images,
                                format!("local-images-{id}-{index}"),
                                false,
                                false,
                                false,
                                cx,
                            ))
                        },
                    )
                    .when(!body.is_empty(), |d| d.child(content)),
            );
        frame.child(message)
    }
    pub(super) fn conversation(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let empty = self.chat().is_some_and(|chat| chat.messages.is_empty());
        let paused = self.chat().is_some_and(|c| c.paused);
        let desktop = self.desktop_button().then(|| {
            self.art.element(
                Art::Symbol("arrow.up.forward.app", 11, theme_muted()),
                14.,
                14.,
                window,
            )
        });
        let follow = self.art.element(
            Art::Symbol(
                if paused {
                    "pause"
                } else {
                    "arrow.down.to.line"
                },
                11,
                theme_muted(),
            ),
            13.,
            13.,
            window,
        );
        let prompts = self.art.element(
            Art::Symbol("clock.arrow.circlepath", 11, theme_muted()),
            13.,
            13.,
            window,
        );
        let mut signal = if empty {
            Some(self.art.element(Art::Signal, 100., 61., window))
        } else {
            None
        };
        let status_snapshot = self
            .project()
            .and_then(Project::active)
            .and_then(|slot| match &slot.kind {
                Kind::Chat(chat) => Some((
                    chat.switching.is_some(),
                    chat.connecting,
                    chat.busy,
                    chat.read_only,
                    chat.pending.is_some(),
                    !chat.questions.is_empty(),
                    chat.failed,
                    chat.interrupted,
                    chat.completed,
                    chat.id.is_some(),
                )),
                _ => None,
            });
        let status_tint = match status_snapshot {
            Some((switching, connecting, busy, _, _, _, _, _, _, _))
                if switching || connecting || busy =>
            {
                theme_accent()
            }
            Some((_, _, _, read_only, pending, questions, _, _, _, _))
                if read_only || pending || questions =>
            {
                AMBER
            }
            Some((_, _, _, _, _, _, true, _, _, _)) => theme_palette().swatches[4],
            Some((_, _, _, _, _, _, _, true, _, _)) => AMBER,
            Some((_, _, false, _, _, _, false, false, _, false)) => theme_muted(),
            _ => theme_success(),
        };
        let status_mark = if status_snapshot.is_some_and(|state| state.2) {
            self.art.running_mark(status_tint, 12., window)
        } else {
            div()
                .size(px(5.))
                .rounded_full()
                .bg(rgb(status_tint))
                .into_any_element()
        };
        let Some(Slot {
            id,
            kind: Kind::Chat(chat),
            ..
        }) = self.project().and_then(Project::active)
        else {
            return col();
        };
        let id = *id;
        let breadcrumb = self
            .room_breadcrumb
            .clone()
            .filter(|breadcrumb| breadcrumb.slot_id == id);
        chat.text_selection.begin_frame();
        let mut view = col().size_full().relative();
        let mut header = row()
            .absolute()
            .top(px(8.))
            .right(px(16.))
            .h(px(38.))
            .border_1()
            .border_color(rgb(theme_edge()))
            .px(px(10.))
            .rounded(px(10.))
            .bg(rgba((theme_panel() << 8) | 236))
            .justify_end();
        if chat.agent == schedule::Agent::Codex {
            let enabled = chat.can_transfer() && self.tools[0].is_some();
            header = header.child(
                action(
                    "open-codex-cli",
                    "在 CLI 中打开此会话",
                    cx,
                    move |app, _, cx| {
                        if enabled {
                            app.open_cli_session(cx)
                        }
                    },
                )
                .h(px(24.))
                .px(px(12.))
                .rounded(px(7.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(theme_highlight(48))
                .when(!enabled, |d| d.opacity(0.45).cursor_default())
                .child(label("在 CLI 中打开", 12., theme_text())),
            );
        } else {
            header = div();
        }
        let mut log = col()
            .id(id)
            .flex_1()
            .gap(px(14.))
            .px(px(20.))
            .pt(px(18.))
            .pb(px(4.));
        if chat.messages.is_empty() && (chat.connecting || chat.read_only) {
            log = log.child(label("正在读取会话记录…", 13., theme_muted()));
        } else if chat.messages.is_empty() {
            log = log.child(
                col()
                    .flex_none()
                    .gap(px(12.))
                    .pb(px(9.))
                    .child(
                        row()
                            .gap(px(12.))
                            .items_center()
                            .child(signal.take().unwrap())
                            .child(
                                col()
                                    .gap(px(2.))
                                    .child(
                                        label("新建对话", 22., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(
                                        label(
                                            self.project().map_or("Codex", |p| p.name.as_str()),
                                            11.,
                                            theme_muted(),
                                        )
                                        .font_family(MONO),
                                    ),
                            ),
                    )
                    .child(
                        row()
                            .gap(px(7.))
                            .child(composer_hint("/", "查看命令", cx))
                            .child(composer_hint("@", "引用文件", cx))
                            .child(composer_hint("$", "选择技能", cx)),
                    ),
            );
        }
        let log = if empty {
            log.into_any_element()
        } else {
            let state = chat.transcript_list();
            let entity = cx.weak_entity();
            state.set_scroll_handler(move |event, _, cx| {
                let _ = entity.update(cx, |a, cx| {
                    if a.project().and_then(|p| p.selected) == Some(id)
                        && let Some(c) = a.chat_mut()
                        && c.paused == event.is_following_tail
                    {
                        c.paused = !event.is_following_tail;
                        cx.notify();
                    }
                });
            });
            let entity = cx.weak_entity();
            let rows = gpui::list(state, move |index, window, app| {
                entity
                    .update(app, |a, cx| a.transcript_row(id, index, window, cx))
                    .unwrap_or_else(|_| div())
                    .into_any_element()
            })
            .size_full();
            col()
                .relative()
                .flex_1()
                .min_h_0()
                .child(rows)
                .when(paused, |d| {
                    d.child(
                        row()
                            .absolute()
                            .bottom(px(14.))
                            .w_full()
                            .justify_center()
                            .gap(px(8.))
                            .child(
                                action("return-top", "回到顶部", cx, |a, _, _| {
                                    if let Some(c) = a.chat_mut() {
                                        c.jump_to_start();
                                    }
                                })
                                .rounded_full()
                                .px(px(14.))
                                .py(px(8.))
                                .bg(rgb(theme_raised()))
                                .border_1()
                                .border_color(rgb(theme_edge()))
                                .child(label(
                                    "↑  回到顶部",
                                    14.,
                                    theme_text(),
                                )),
                            )
                            .child(
                                action("return-latest", "回到最新", cx, |a, _, _| {
                                    if let Some(c) = a.chat_mut() {
                                        c.follow_output(true);
                                    }
                                })
                                .rounded_full()
                                .px(px(14.))
                                .py(px(8.))
                                .bg(rgb(theme_raised()))
                                .border_1()
                                .border_color(rgb(theme_edge()))
                                .child(label(
                                    "↓  回到最新",
                                    14.,
                                    theme_text(),
                                )),
                            ),
                    )
                })
                .into_any_element()
        };
        view = view.child(log).child(header);
        if let Some(breadcrumb) = breadcrumb {
            let task_title = breadcrumb.task_title.clone();
            let agent_name = breadcrumb.agent_name.clone();
            view = view.child(
                row()
                    .absolute()
                    .top(px(8.))
                    .left(px(16.))
                    .h(px(38.))
                    .max_w(px(420.))
                    .gap(px(7.))
                    .px(px(8.))
                    .rounded(px(10.))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .bg(rgba((theme_panel() << 8) | 236))
                    .child(
                        action(
                            "room-breadcrumb-back",
                            "返回任务协作室",
                            cx,
                            |app, _, cx| app.act(Action::RoomBreadcrumbBack, cx),
                        )
                        .size(px(24.))
                        .rounded(px(6.))
                        .child(label("‹", 17., theme_accent())),
                    )
                    .child(
                        col()
                            .min_w_0()
                            .gap(px(1.))
                            .child(label("任务协作室", 9., theme_accent()))
                            .child(
                                row()
                                    .min_w_0()
                                    .gap(px(4.))
                                    .child(label(task_title, 10.5, theme_text()).flex_1())
                                    .child(label(format!("· {agent_name}"), 9., theme_muted())),
                            ),
                    ),
            );
        }
        if let Some((request, message)) = &chat.pending {
            let allow = request.clone();
            let decline = request.clone();
            view = view.child(
                col()
                    .flex_none()
                    .gap(px(6.))
                    .p(px(10.))
                    .rounded(px(9.))
                    .bg(rgb(theme_raised()))
                    .child(label("需要批准", 12., AMBER).font_weight(Weight::SEMIBOLD))
                    .child(
                        div()
                            .id("approval")
                            .max_h(px(96.))
                            .overflow_y_scroll()
                            .child(message.clone()),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(chip("拒绝", cx, move |app, _, cx| {
                                app.chat_request(
                                    Some(Request::Decision(decline.clone(), false)),
                                    cx,
                                )
                            }))
                            .child(
                                chip("允许本次", cx, move |app, _, cx| {
                                    app.chat_request(
                                        Some(Request::Decision(allow.clone(), true)),
                                        cx,
                                    )
                                })
                                .text_color(rgb(theme_accent())),
                            ),
                    ),
            );
        }
        if let Some(question) = chat.questions.front() {
            let qid = question.id.clone();
            let mut panel = col()
                .flex_none()
                .gap(px(7.))
                .p(px(10.))
                .rounded(px(9.))
                .bg(rgb(theme_raised()))
                .border_1()
                .border_color(theme_tint(theme_accent(), 73))
                .child(
                    label("Codex 正在等待回答", 12., theme_accent()).font_weight(Weight::SEMIBOLD),
                );
            for (index, item) in question.items.iter().enumerate() {
                panel = panel.child(
                    col()
                        .gap(px(4.))
                        .child(label(item.header.clone(), 10., theme_muted()))
                        .child(label(item.prompt.clone(), 12., theme_text())),
                );
                for (option, (name, description)) in item.options.iter().enumerate() {
                    let selected = item.selected == Some(option);
                    let label_text = name.clone();
                    let question_id = qid.clone();
                    panel = panel.child(
                        action(
                            ("answer-option", index * 64 + option),
                            label_text.clone(),
                            cx,
                            move |app, _, cx| {
                                if let Some(question) = app
                                    .chat_mut()
                                    .and_then(|chat| chat.questions.front_mut())
                                    .filter(|q| q.id == question_id)
                                    && let Some(item) = question.items.get_mut(index)
                                {
                                    item.selected = Some(option)
                                }
                                cx.notify()
                            },
                        )
                        .justify_start()
                        .gap(px(6.))
                        .h(px(25.))
                        .child(label(
                            if selected { "◉" } else { "○" },
                            12.,
                            if selected {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                        ))
                        .child(label(label_text, 11., theme_text()).flex_1())
                        .child(label(
                            description.clone(),
                            10.,
                            theme_muted(),
                        )),
                    );
                }
                if item.free {
                    let secret = item.secret;
                    panel = panel.child(self.input(
                        Field::Answer(index),
                        if secret {
                            "输入机密回答…"
                        } else {
                            "输入回答…"
                        },
                        cx,
                    ));
                }
            }
            panel = panel.child(chip("提交回答", cx, |app, _, cx| app.answer(cx)));
            view = view.child(panel);
        }
        if !chat.queued.is_empty()
            || !chat.server_queue.is_empty()
            || !chat.pending_queue.is_empty()
        {
            let mut queued = col()
                .flex_none()
                .p(px(7.))
                .gap(px(4.))
                .rounded(px(8.))
                .bg(rgb(theme_panel()))
                .child(
                    row()
                        .gap(px(8.))
                        .child(label(
                            format!(
                                "等待队列 · {}",
                                chat.queued.len()
                                    + chat.server_queue.len()
                                    + chat.pending_queue.len()
                            ),
                            10.,
                            AMBER,
                        ))
                        .child(div().flex_1())
                        .when(
                            !chat.busy && chat.queued.is_empty() && !chat.server_queue.is_empty(),
                            |d| {
                                d.child(chip("运行下一条", cx, |app, _, cx| {
                                    if let Some(chat) = app.chat_mut()
                                        && let Err(error) = chat.request(Request::QueueStart(None))
                                    {
                                        app.notice = error.to_string();
                                    }
                                    cx.notify();
                                }))
                            },
                        )
                        .when(!chat.busy && !chat.queued.is_empty(), |d| {
                            d.child(chip("运行本地消息", cx, |app, _, cx| {
                                if let Some(chat) = app.chat_mut()
                                    && let Err(error) = chat.start_next()
                                {
                                    app.notice = error.to_string();
                                }
                                cx.notify();
                            }))
                        }),
                );
            for (index, item) in chat.queued.iter().enumerate() {
                queued = queued.child(
                    row()
                        .gap(px(4.))
                        .child(
                            label(
                                format!("{}. {}", index + 1, item.preview()),
                                10.,
                                theme_text(),
                            )
                            .flex_1(),
                        )
                        .child(
                            action(("queue-up", index), "提前", cx, move |app, _, cx| {
                                if index > 0 {
                                    if let Some(chat) = app.chat_mut() {
                                        chat.queued.swap(index, index - 1)
                                    }
                                    cx.notify()
                                }
                            })
                            .child("↑"),
                        )
                        .child(
                            action(("queue-down", index), "延后", cx, move |app, _, cx| {
                                if let Some(chat) = app.chat_mut()
                                    && index + 1 < chat.queued.len()
                                {
                                    chat.queued.swap(index, index + 1)
                                }
                                cx.notify()
                            })
                            .child("↓"),
                        )
                        .child(
                            action(
                                ("queue-remove", index),
                                "移出队列",
                                cx,
                                move |app, _, cx| {
                                    if let Some(chat) = app.chat_mut()
                                        && index < chat.queued.len()
                                    {
                                        chat.queued.remove(index);
                                    }
                                    cx.notify()
                                },
                            )
                            .child("×"),
                        ),
                );
            }
            for (index, item) in chat.server_queue.iter().enumerate() {
                queued = queued.child(
                    row()
                        .gap(px(4.))
                        .child(
                            label(
                                format!("{}. {}", index + 1, item.preview),
                                10.,
                                theme_text(),
                            )
                            .flex_1(),
                        )
                        .when(item.image_count > 0, |d| {
                            d.child(label(
                                format!("+{} 图", item.image_count),
                                9.,
                                theme_muted(),
                            ))
                        })
                        .child(
                            action(
                                ("server-queue-up", index),
                                "提前",
                                cx,
                                move |app, _, cx| {
                                    if index > 0
                                        && let Some(chat) = app.chat_mut()
                                    {
                                        let mut ids = chat
                                            .server_queue
                                            .iter()
                                            .map(|item| item.id.clone())
                                            .collect::<Vec<_>>();
                                        ids.swap(index, index - 1);
                                        if let Err(error) = chat.request(Request::QueueReorder(ids))
                                        {
                                            app.notice = error.to_string();
                                        }
                                    }
                                    cx.notify();
                                },
                            )
                            .child("↑"),
                        )
                        .child(
                            action(
                                ("server-queue-down", index),
                                "延后",
                                cx,
                                move |app, _, cx| {
                                    if let Some(chat) = app.chat_mut()
                                        && index + 1 < chat.server_queue.len()
                                    {
                                        let mut ids = chat
                                            .server_queue
                                            .iter()
                                            .map(|item| item.id.clone())
                                            .collect::<Vec<_>>();
                                        ids.swap(index, index + 1);
                                        if let Err(error) = chat.request(Request::QueueReorder(ids))
                                        {
                                            app.notice = error.to_string();
                                        }
                                    }
                                    cx.notify();
                                },
                            )
                            .child("↓"),
                        )
                        .child(
                            action(
                                ("server-queue-remove", index),
                                "移出队列",
                                cx,
                                move |app, _, cx| {
                                    if let Some(chat) = app.chat_mut()
                                        && let Some(item) = chat.server_queue.get(index)
                                        && let Err(error) =
                                            chat.request(Request::QueueRemove(item.id.clone()))
                                    {
                                        app.notice = error.to_string();
                                    }
                                    cx.notify();
                                },
                            )
                            .child("×"),
                        ),
                );
            }
            for (index, item) in chat.pending_queue.values().enumerate() {
                queued = queued.child(
                    label(format!("{} · 正在加入", item.preview()), 10., theme_muted())
                        .id(("pending-queue", index)),
                );
            }
            view = view.child(queued);
        }
        if !chat.read_only && !chat.pending_steers.is_empty() {
            let mut pending = col()
                .flex_none()
                .mx(px(14.))
                .mb(px(5.))
                .px(px(10.))
                .py(px(7.))
                .gap(px(5.))
                .rounded(px(9.))
                .bg(preferences::surface_ink(theme_panel(), 0.84))
                .border_1()
                .border_color(rgba((theme_accent() << 8) | 64))
                .child(
                    row()
                        .gap(px(6.))
                        .child(label(
                            format!("等待 Codex 确认消息 · {}", chat.pending_steers.len()),
                            10.,
                            theme_accent(),
                        ))
                        .child(div().flex_1())
                        .child(label("补充消息尚未加入记录", 9., theme_muted())),
                );
            for item in &chat.pending_steers {
                pending = pending.child(
                    row()
                        .gap(px(6.))
                        .child(label("›", 11., theme_accent()))
                        .child(label(item.preview.clone(), 10., theme_text()).flex_1())
                        .when(item.image_count > 0, |d| {
                            d.child(label(
                                format!("+{} 图", item.image_count),
                                9.,
                                theme_muted(),
                            ))
                        })
                        .when(item.accepted, |d| {
                            d.child(label("已接受", 9., theme_accent()))
                        }),
                );
            }
            view = view.child(pending);
        }
        let working = chat.working_status();
        let working_active = working.is_some();
        if chat.read_only {
            let problem = chat.read_error.clone().unwrap_or_else(|| {
                "其他 Codex 客户端正在使用此会话，正在跟随已保存的记录。".into()
            });
            view = view.child(
                col()
                    .flex_none()
                    .gap(px(8.))
                    .mx(px(14.))
                    .p(px(12.))
                    .rounded(px(10.))
                    .bg(rgb(theme_raised()))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(AMBER))
                            .child(problem),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                chip("重试写入连接", cx, |app, _, cx| {
                                    app.switch_client(chat::Switch::Retry, cx)
                                })
                                .bg(rgb(theme_edge()))
                                .when(!chat.can_transfer(), |d| d.opacity(0.45)),
                            )
                            .child(
                                button("新建 Codex 会话", Action::NewChat, cx)
                                    .px(px(8.))
                                    .h(px(24.))
                                    .bg(rgb(theme_edge()))
                                    .child("新建 Codex 会话"),
                            ),
                    ),
            );
        } else {
            if let Some((header, elapsed)) = working {
                // One wake-up for the next visible second. GPUI drops the task
                // along with this row on tab changes, streaming or completion.
                let seconds = elapsed.as_secs();
                let key = format!("working-{id}-{}-{seconds}", chat.run_version);
                window.use_keyed_state::<gpui::Task<()>>(key, cx, |_, cx| {
                    cx.spawn(async move |this, cx| {
                        let remaining = Duration::from_secs(1)
                            - Duration::from_nanos(elapsed.subsec_nanos().into());
                        cx.background_executor().timer(remaining).await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    })
                });
                view = view.child(working_line(&header, seconds, self.font_size * 0.92));
            }
            view = view.child(self.composer(false, chat.busy, cx));
        }
        let footer_size = (self.font_size * 0.65).max(10.);
        let mut footer = row()
            .font_family(self.typography.family())
            .flex_none()
            .h(px(30.))
            .gap(px(8.))
            .px(px(20.))
            .child(row().w(px(12.)).justify_center().child(status_mark))
            .child(label(
                if chat.switching.is_some() || chat.connecting {
                    "连接中"
                } else if chat.read_only {
                    "只读"
                } else if chat.pending.is_some() {
                    "等待批准"
                } else if !chat.questions.is_empty() {
                    "等待输入"
                } else if chat.busy {
                    "运行中"
                } else if chat.interrupted {
                    "已中断"
                } else if chat.failed {
                    "出错"
                } else if chat.id.is_none() {
                    "未启动"
                } else if chat.completed {
                    "已完成"
                } else {
                    "就绪"
                },
                footer_size,
                status_tint,
            ))
            .child(
                label(
                    if !chat.writable() {
                        ""
                    } else if chat.stopping {
                        "正在中断…"
                    } else if working_active {
                        if chat.turn.is_none() {
                            "Tab 排队 · ⇧↵ 换行"
                        } else if store::flag("oneComposerCommandReturn", false) {
                            "⌘↵ 补充 · Tab 排队 · ↵ 换行"
                        } else {
                            "↵ 补充 · Tab 排队 · ⇧↵ 换行"
                        }
                    } else if chat.busy {
                        if chat.agent == schedule::Agent::Codex && chat.turn.is_some() {
                            if store::flag("oneComposerCommandReturn", false) {
                                "⌘↵ 补充 · Tab 排队 · Esc 中断 · ↵ 换行"
                            } else {
                                "↵ 补充 · Tab 排队 · Esc 中断 · ⇧↵ 换行"
                            }
                        } else {
                            "Esc 中断 · Tab 排队 · ⇧↵ 换行"
                        }
                    } else {
                        if store::flag("oneComposerCommandReturn", false) {
                            "⌘↵ 发送 · ↵ 换行"
                        } else {
                            "↵ 发送 · ⇧↵ 换行"
                        }
                    },
                    footer_size,
                    theme_muted(),
                )
                .flex_1(),
            );
        if let Some(icon) = desktop {
            let enabled = chat.can_transfer() && !chat.messages.is_empty();
            footer = footer.child(
                action(
                    "open-codex-desktop",
                    "在 Codex 中打开此会话",
                    cx,
                    move |app, _, cx| {
                        if enabled {
                            app.switch_client(chat::Switch::Desktop, cx)
                        }
                    },
                )
                .when(!enabled, |d| d.opacity(0.4).cursor_default())
                .child(icon),
            );
        }
        footer = footer.child(
            action("session-menu", "更多会话操作", cx, |app, _, cx| {
                app.picker.token = if app.picker.token.as_ref().is_some_and(|t| t.kind == '!') {
                    None
                } else {
                    Some(composer::Token {
                        kind: '!',
                        query: String::new(),
                        range: 0..0,
                    })
                };
                cx.notify()
            })
            .border_1()
            .border_color(rgb(theme_edge()))
            .rounded(px(3.))
            .px(px(4.))
            .child(label("⌘1", 10., theme_muted()).font_family(MONO)),
        );
        footer = footer.child(
            action(
                "session-follow",
                if chat.paused {
                    "跟随最新输出"
                } else {
                    "暂停跟随输出"
                },
                cx,
                |app, _, cx| {
                    if let Some(chat) = app.chat_mut() {
                        chat.follow_output(chat.paused);
                    }
                    cx.notify()
                },
            )
            .child(follow),
        );
        footer =
            footer.child(button("提示词足迹", Action::Panel(Panel::Prompts), cx).child(prompts));
        view = view.child(footer);
        if self.picker.token.as_ref().is_some_and(|t| t.kind == '!') {
            view = view.child(
                col()
                    .absolute()
                    .right(px(8.))
                    .bottom(px(31.))
                    .w(px(175.))
                    .gap(px(3.))
                    .p(px(6.))
                    .rounded(px(8.))
                    .bg(rgb(theme_panel()))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .child(chip("重命名会话", cx, |app, _, cx| {
                        app.picker = Default::default();
                        app.rename_session();
                        cx.notify()
                    }))
                    .child(chip("在 CLI 中打开", cx, |app, _, cx| {
                        app.open_cli_session(cx)
                    }))
                    .child(chip("复制会话 ID", cx, |app, _, cx| {
                        app.act(Action::CopySessionId, cx)
                    }))
                    .child(chip("文件", cx, |app, _, cx| {
                        app.picker = Default::default();
                        app.act(Action::Files, cx)
                    }))
                    .child(chip("变更", cx, |app, _, cx| {
                        app.picker = Default::default();
                        app.act(Action::Changes, cx)
                    }))
                    .child(chip("关闭会话", cx, |app, _, cx| {
                        app.picker = Default::default();
                        app.act(Action::CloseTab, cx)
                    })),
            );
        }
        view
    }
}

use super::*;
use wechat::{AGENTS, COMMANDS, INTRO, NOTE, Popup, State};

fn paragraph(text: impl Into<gpui::SharedString>, size: f32, color: u32) -> Div {
    div()
        .text_color(rgb(color))
        .text_size(px(size))
        .line_height(px(size + 4.))
        .whitespace_normal()
        .child(text.into())
}
fn popup(width: f32) -> Div {
    col()
        .w(px(width))
        .gap(px(12.))
        .p(px(18.))
        .rounded(px(14.))
        .shadow_lg()
        .border_1()
        .border_color(rgb(theme_edge()))
        .bg(rgb(theme_raised()))
}
impl NullwaveApp {
    pub(super) fn wechat_header_actions(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let mut actions = row().gap(px(12.)).flex_none();
        if self.wechat.state.connected() {
            let retry = self.wechat.receive_error.is_some();
            let tint = if retry { AMBER } else { theme_accent() };
            actions = actions.child(
                action(
                    "wechat-account",
                    "查看账号和连接状态，或重新绑定微信",
                    cx,
                    |a, _, _| {
                        a.wechat.popup = Popup::Account;
                        a.wechat_guide = false;
                    },
                )
                .gap(px(5.))
                .px(px(8.))
                .py(px(4.))
                .rounded_full()
                .bg(rgba((tint << 8) | 23))
                .child(div().size(px(6.)).rounded_full().bg(rgb(tint)))
                .child(label(if retry { "重连中" } else { "已连接" }, 11., tint))
                .child(self.symbol("chevron.down", 8, tint, 10., window)),
            );
        }
        actions.child(
            action(
                "settings-wechat-guide",
                "查看和复制微信指令",
                cx,
                |a, _, _| {
                    a.wechat_guide = true;
                    a.wechat.popup = Popup::None;
                    a.guide_copied = None;
                },
            )
            .h(px(26.))
            .gap(px(6.))
            .child(self.symbol("book", 12, theme_muted(), 16., window))
            .child(label("指令指南", 12., theme_muted()).font_weight(Weight::MEDIUM)),
        )
    }
    pub(super) fn wechat_details(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        if !self.wechat.enabled {
            return label(
                "开启后用微信扫码连接，即可从手机新建会话、发送任务和查看结果。",
                12.,
                theme_muted(),
            )
            .whitespace_normal();
        }
        if !self.wechat.state.connected() {
            return self.wechat_pairing(window, cx);
        }
        let (project, target, had_target) = self.wechat_selection();
        let mut line = row().gap(px(10.)).min_h(px(20.));
        if let Some((name, _)) = &target {
            if let Some((_, _, tool)) = AGENTS.iter().find(|a| a.0 == *name) {
                line = line.child(self.art.element(
                    Art::Tool(*tool, theme_accent()),
                    16.,
                    16.,
                    window,
                ));
            }
        } else {
            line = line.child(self.symbol("bubble.left", 12, theme_muted(), 16., window));
        }
        if let Some(index) = project {
            line = line
                .child(label(self.projects[index].name.clone(), 12., theme_text()).max_w(px(160.)))
                .child(self.symbol("chevron.right", 9, theme_muted(), 10., window));
        }
        line = if let Some((tool, title)) = target {
            line.child(label(tool, 12., theme_muted()))
                .child(label(title, 12., theme_text()).flex_1())
        } else {
            line.child(
                label(
                    if had_target {
                        "原会话已失效"
                    } else {
                        "未选择会话"
                    },
                    12.,
                    theme_text(),
                )
                .flex_none(),
            )
            .child(
                label(
                    "在微信发 /n 新建，或发 /c 继续 Mac 当前会话",
                    11.,
                    theme_muted(),
                )
                .flex_1(),
            )
        };
        line = line.child(
            action("wechat-new", "新建微信会话", cx, |a, _, _| {
                a.open_wechat_create()
            })
            .gap(px(4.))
            .flex_none()
            .child(self.symbol("plus", 12, theme_accent(), 14., window))
            .child(label("新建会话", 12., theme_accent())),
        );
        let can_send = self.wechat.can_send();
        let mut bar = row()
            .gap(px(8.))
            .pl(px(12.))
            .pr(px(7.))
            .h(px(36.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(if self.field == Field::WeChatMessage {
                theme_accent()
            } else {
                theme_edge()
            }))
            .bg(rgba((theme_base() << 8) | 153))
            .text_size(px(12.));
        if self.wechat.can_reply() {
            bar = bar.child(self.input(Field::WeChatMessage, "发到微信，回车发送", cx))
        } else {
            bar = bar.child(
                label(
                    "先在微信向 ClawBot 发送 /h，即可在这里回复",
                    12.,
                    theme_muted(),
                )
                .flex_1(),
            )
        }
        if self.wechat.message.len() > 8192 {
            bar = bar.child(label("超过 8192 字节，请分开发送", 11., AMBER))
        } else if self.wechat.sending {
            bar = bar.child(label("发送中…", 11., theme_muted()))
        } else if self.wechat.sent && self.wechat.message.is_empty() {
            bar = bar.child(label("已发送", 11., theme_muted()))
        }
        bar = bar.child(
            action("wechat-send", "发送到绑定微信", cx, |a, _, cx| {
                a.send_wechat(cx)
            })
            .size(px(24.))
            .child(self.symbol(
                "arrow.up.circle.fill",
                22,
                if can_send {
                    theme_accent()
                } else {
                    theme_muted()
                },
                24.,
                window,
            )),
        );
        let mut body = col().gap(px(12.)).child(line).child(bar);
        for err in [&self.wechat.receive_error, &self.wechat.send_error]
            .into_iter()
            .flatten()
        {
            body = body.child(paragraph(format!("⚠  {err}"), 11., AMBER));
        }
        body
    }
    fn wechat_pairing(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let mut panel = row()
            .size(px(180.))
            .flex_none()
            .justify_center()
            .rounded(px(12.))
            .bg(rgb(0xffffff))
            .border_1()
            .border_color(rgb(theme_edge()));
        let loading = self.wechat.state == State::Loading;
        if let Some((_, img)) = &self.wechat.qr {
            panel = panel.child(
                gpui::img(img.clone())
                    .size(px(164.))
                    .object_fit(gpui::ObjectFit::Contain),
            );
        } else {
            panel = panel.child(self.symbol(
                if loading {
                    "arrow.triangle.2.circlepath"
                } else {
                    "qrcode"
                },
                30,
                0xa3a3a3,
                42.,
                window,
            ));
        }
        let (icon, color, button) = match self.wechat.state {
            State::Loading => ("arrow.triangle.2.circlepath", theme_accent(), "取消"),
            State::Verifying(_) => ("lock", theme_accent(), "刷新二维码"),
            State::Waiting => ("qrcode.viewfinder", theme_accent(), "刷新二维码"),
            State::Scanned => ("checkmark.circle", theme_accent(), "刷新二维码"),
            State::Expired => ("clock", theme_muted(), "生成二维码"),
            State::Failed(_) => ("exclamationmark.circle", AMBER, "生成二维码"),
            _ => ("circle.dashed", theme_muted(), "生成二维码"),
        };
        let mut body = col().flex_1().gap(px(12.)).child(
            row()
                .gap(px(6.))
                .child(self.symbol(icon, 12, color, 16., window))
                .child(
                    paragraph(self.wechat.state.label().to_owned(), 12., color)
                        .font_weight(Weight::SEMIBOLD),
                ),
        );
        if matches!(self.wechat.state, State::Verifying(_)) {
            body = body.child(
                row()
                    .gap(px(8.))
                    .child(
                        row()
                            .h(px(28.))
                            .w(px(165.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(if self.field == Field::WeChatCode {
                                theme_accent()
                            } else {
                                theme_edge()
                            }))
                            .bg(rgb(theme_base()))
                            .child(self.input(Field::WeChatCode, "微信配对码", cx)),
                    )
                    .child(
                        chip("确认", cx, |a, _, cx| a.verify_wechat(cx)).text_color(rgb(
                            if self.wechat.valid_code() {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                        )),
                    ),
            );
        }
        let mut buttons = row().gap(px(8.)).child(
            chip(button, cx, move |a, _, cx| {
                if loading {
                    a.reset_wechat(true)
                } else {
                    a.start_wechat(false, cx)
                }
            })
            .bg(rgba((theme_accent() << 8) | 36)),
        );
        if self.wechat.qr.is_some() {
            buttons = buttons.child(
                chip(
                    if self.wechat.copied {
                        "已复制"
                    } else {
                        "复制扫码链接"
                    },
                    cx,
                    |a, _, cx| {
                        if let Some((value, _)) = &a.wechat.qr {
                            cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                            a.wechat.copied = true;
                            a.clear_wechat_feedback(cx)
                        }
                    },
                )
                .bg(rgb(theme_edge())),
            );
        }
        row().gap(px(18.)).child(panel).child(body.child(paragraph("用微信扫一扫，在手机上确认连接。凭据保存在本机钥匙串。连接后，向 ClawBot 发送 /h 查看用法。",12.,theme_muted())).child(buttons))
    }
    pub(super) fn wechat_popover(
        &mut self,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let body = if self.wechat_guide {
            let mut guide = popup(444.)
                .gap(px(4.))
                .child(label("微信指令指南", 15., theme_text()).font_weight(Weight::SEMIBOLD))
                .child(paragraph(INTRO, 12., theme_muted()).mt(px(6.)));
            for (index, (title, command, detail)) in COMMANDS.into_iter().enumerate() {
                if !title.is_empty() {
                    guide = guide.child(
                        label(title, 12., theme_text())
                            .mt(px(8.))
                            .font_weight(Weight::SEMIBOLD),
                    );
                }
                let copied = self.guide_copied == Some(index);
                guide = guide.child(
                    action(
                        ("wechat-guide-command", index),
                        format!("复制 {command}，{detail}"),
                        cx,
                        move |a, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(command.into()));
                            a.guide_copied = Some(index);
                            a.clear_wechat_feedback(cx);
                        },
                    )
                    .h(px(20.))
                    .justify_start()
                    .gap(px(8.))
                    .child(
                        label(command, 12., theme_accent())
                            .font_family(MONO)
                            .w(px(108.))
                            .flex_none(),
                    )
                    .child(label(detail, 12., theme_text()).flex_1())
                    .child(self.symbol(
                        if copied { "checkmark" } else { "doc.on.doc" },
                        10,
                        theme_muted(),
                        13.,
                        window,
                    )),
                );
            }
            guide
                .child(div().w_full().h(px(1.)).my(px(6.)).bg(rgb(theme_edge())))
                .child(paragraph(NOTE, 12., theme_muted()))
        } else {
            match self.wechat.popup {
                Popup::None => return None,
                Popup::Account => {
                    let State::Connected(account) = &self.wechat.state else {
                        return None;
                    };
                    let status = self.wechat.receive_error.as_deref().unwrap_or(
                        if self.wechat.can_reply() {
                            "正在接收微信私聊"
                        } else {
                            "等待微信发来第一条消息"
                        },
                    );
                    popup(268.)
                        .child(
                            label("微信 ClawBot 账号", 14., theme_text())
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(label(account.clone(), 12., theme_text()).font_family(MONO))
                        .child(paragraph(status.to_owned(), 12., theme_muted()))
                        .child(div().w_full().h(px(1.)).bg(rgb(theme_edge())))
                        .child(paragraph(
                            "重新绑定会断开当前连接并清除微信的会话选择。Mac 上的任务会继续执行。",
                            12.,
                            theme_muted(),
                        ))
                        .child(
                            chip("重新绑定", cx, |a, _, cx| a.start_wechat(false, cx))
                                .bg(rgb(theme_edge())),
                        )
                }
                _ => self.wechat_new_session(cx),
            }
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_end()
                .items_center()
                .pr(px(58.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|a, e, w, cx| {
                        let _ = (e, w);
                        a.wechat_guide = false;
                        a.wechat.popup = Popup::None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(body.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
        )
    }
    fn wechat_new_session(&self, cx: &Context<Self>) -> Div {
        let mut body = popup(360.)
            .child(label("新建微信会话", 14., theme_text()).font_weight(Weight::SEMIBOLD));
        let close = chip("取消", cx, |a, _, _| a.wechat.popup = Popup::None).bg(rgb(theme_edge()));
        if self.projects.is_empty() {
            return body
                .child(paragraph(
                    "请先在 Mac 打开一个项目，然后再新建会话。",
                    12.,
                    theme_muted(),
                ))
                .child(close);
        }
        let title = |p: &Project| {
            if self.projects.iter().filter(|q| q.name == p.name).count() > 1 {
                p.root.display().to_string()
            } else {
                p.name.clone()
            }
        };
        let current = self
            .projects
            .iter()
            .find(|p| Some(p.instance) == self.wechat.new_project)
            .map(title)
            .unwrap_or_else(|| "项目已关闭".into());
        let selected = self.wechat.new_agent;
        for (key, value, mode) in [
            ("项目", current, Popup::Projects),
            ("Agent", AGENTS[selected].1.into(), Popup::Agents),
        ] {
            body = body.child(
                row()
                    .gap(px(14.))
                    .child(label(key, 12., theme_muted()).w(px(48.)))
                    .child(
                        action(key, key, cx, move |a, _, _| {
                            a.wechat.popup = if a.wechat.popup == mode {
                                Popup::Create
                            } else {
                                mode
                            }
                        })
                        .flex_1()
                        .h(px(26.))
                        .px(px(8.))
                        .bg(rgb(theme_edge()))
                        .child(label(value, 12., theme_text()).flex_1())
                        .child("⌄"),
                    ),
            );
            if self.wechat.popup == mode {
                let mut list = col()
                    .id("wechat-choices")
                    .max_h(px(234.))
                    .overflow_y_scroll()
                    .bg(rgb(theme_panel()));
                let values = if mode == Popup::Projects {
                    self.projects
                        .iter()
                        .map(|p| (Some(p.instance), title(p)))
                        .collect::<Vec<_>>()
                } else {
                    AGENTS.iter().map(|a| (None, a.1.to_owned())).collect()
                };
                for (index, (id, title)) in values.into_iter().enumerate() {
                    list = list.child(
                        action(
                            ("wechat-choice", index),
                            title.clone(),
                            cx,
                            move |a, _, _| {
                                if let Some(id) = id {
                                    a.wechat.new_project = Some(id)
                                } else {
                                    a.wechat.new_agent = index
                                }
                                a.wechat.creation_error = None;
                                a.wechat.popup = Popup::Create;
                            },
                        )
                        .flex_none()
                        .h(px(26.))
                        .px(px(9.))
                        .justify_start()
                        .child(label(title, 12., theme_text())),
                    );
                }
                body = body.child(list)
            }
        }
        body = body.child(paragraph(
            "微信会自动选中新会话，Mac 上的会话保持不变。",
            12.,
            theme_muted(),
        ));
        if let Some(reason) = &self.wechat.creation_error {
            body = body.child(paragraph(reason.clone(), 12., AMBER))
        }
        let command = if selected == 0 {
            "/n".to_owned()
        } else {
            format!("/n {}", AGENTS[selected].0)
        };
        body.child(
            row()
                .gap(px(8.))
                .child(
                    label(command, 12., theme_muted())
                        .font_family(MONO)
                        .flex_1(),
                )
                .child(close)
                .child(
                    chip("创建并选中", cx, |a, _, cx| {
                        a.confirm_wechat_create(cx)
                    })
                    .bg(rgb(theme_accent()))
                    .text_color(rgb(theme_base())),
                ),
        )
    }
}

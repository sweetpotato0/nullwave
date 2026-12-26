use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn display(path: &std::path::Path) -> String {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(relative) = path.strip_prefix(home)
    {
        return format!("~/{}", relative.display());
    }
    path.display().to_string()
}

impl NullwaveApp {
    fn animate_trace(
        &mut self,
        l: Layout,
        width: f32,
        height: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // A GPUI sheet covers the native signal layer. Keep its paused
        // bitmap stable instead of rasterizing a new waveform for each tick.
        if self.panel.is_some() && !self.art.popup.active() {
            return;
        }
        if self.still
            || !window.is_visible()
            || !window.is_window_active()
            || objc2_app_kit::NSWorkspace::sharedWorkspace()
                .accessibilityDisplayShouldReduceMotion()
        {
            self.trace = (0., 0., 0.);
            return;
        }
        if self.frame_pending {
            return;
        }
        let p = window.mouse_position();
        let x = (f32::from(p.x) - f32::from(window.viewport_size().width) + 6. + width) / width;
        let y = (f32::from(p.y) - 44.) / height;
        let offset = if self.panel.is_none()
            && (0.0..=1.).contains(&x)
            && (0.0..=1.).contains(&y)
            && l.height >= height
        {
            (x - 0.5, y - 0.5)
        } else {
            (0., 0.)
        };
        let seconds = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64()
            - 978307200.;
        self.trace = (
            seconds.rem_euclid(64.) * std::f64::consts::PI / 32.,
            offset.0.into(),
            offset.1.into(),
        );
        self.frame_pending = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_micros(83333))
                .await;
            let _ = this.update(cx, |a, cx| {
                a.frame_pending = false;
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn launcher(
        &mut self,
        l: Layout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let narrow = l.width < 510.;
        let gutter = if narrow { 15. } else { 22. };
        let scale = window.scale_factor();
        let logical = (f64::from(l.height) * if self.current.is_none() { 0.48 } else { 0.36 })
            .clamp(148., if narrow { 205. } else { 280. });
        let height = (logical as f32 * scale).round() / scale;
        let wave = (l.width * if narrow { 0.5 } else { 0.55 } * scale).round() / scale;
        self.animate_trace(l, wave, height, window, cx);
        let x = f32::from(window.viewport_size().width) - l.width - 6.;
        let art = Art::Hero {
            panel_height: l.height,
            project: self.project().map(|p| (p.name.clone(), display(&p.root))),
            state: self.open_state,
            trace: self.trace,
        };
        let native = self.native_chrome()
            && self.art.show_header(
                window,
                &art,
                x,
                l.width,
                height,
                self.launch_scroll.offset().y.into(),
                cx,
            );
        let mut hero = div()
            .relative()
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .flex_none();
        if !native {
            hero = hero.child(at(0., 0.).child(self.art.region(
                art,
                l.width,
                height,
                (x, 44.),
                self.aurora,
                window,
            )));
        }
        if self.current.is_none() {
            let y = 165. + ((height - 280.) * 0.5 * scale).ceil() / scale
                - if narrow { 7. } else { 0. };
            hero = hero.child(
                at(gutter, y).child(
                    div()
                        .id("open-project")
                        .role(Role::Button)
                        .aria_label("打开项目")
                        .cursor_pointer()
                        .on_hover(cx.listener(|a, hover: &bool, _, cx| {
                            a.open_state = if *hover {
                                Control::Hover
                            } else {
                                Control::Rest
                            };
                            cx.notify();
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|a, _, _, cx| {
                                a.open_state = Control::Pressed;
                                cx.notify();
                            }),
                        )
                        .on_mouse_up_out(
                            MouseButton::Left,
                            cx.listener(|a, _, _, cx| {
                                if a.open_state != Control::Rest {
                                    a.open_state = Control::Rest;
                                    cx.notify();
                                }
                            }),
                        )
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.open_state = Control::Rest;
                            a.act(Action::Open, cx)
                        }))
                        .w(px(if scale == 2. { 136.5 } else { 138. }))
                        .h(px(34.)),
                ),
            );
        }
        let tools = self.project().is_none_or(|p| p.history.is_empty());
        let lower_h = (l.height - height).max(if self.current.is_some() { 276. } else { 146. });

        let composer = self.project().map(|p| {
            (
                p.draft.is_empty() && self.field != Field::Composer,
                !p.draft.trim().is_empty(),
                self.font_size,
            )
        });
        let mut body = col()
            .relative()
            .flex_none()
            .min_h(px(lower_h))
            .px(px(gutter))
            .py(px(19.))
            .gap(px(22.))
            .child(at(0., 0.).child(self.art.region(
                Art::Lower {
                    header: height,
                    tools,
                    loaded: self.loaded,
                    composer,
                },
                l.width,
                lower_h,
                (x, 44. + height),
                self.aurora,
                window,
            )));
        if let Some((_, enabled, _)) = composer {
            let mut send = row().size(px(29.));
            if enabled {
                send = send.child(
                    action("send-first", "发送首条消息", cx, |a, _, cx| {
                        a.send(cx)
                    })
                    .size_full(),
                );
            }
            body = body.child(
                col()
                    .relative()
                    .flex_none()
                    .h(px(98.))
                    .child(
                        at(13., 51.5).child(
                            button("引用项目文件", Action::Files, cx)
                                .w(px(21.))
                                .h(px(24.)),
                        ),
                    )
                    .child(
                        at(43., 29.)
                            .right(px(61.))
                            .h(px(69.))
                            .flex()
                            .items_center()
                            .text_size(px(self.font_size))
                            .line_height(px(self.typography.line(self.font_size)))
                            .font_family(self.typography.family())
                            .font_weight(self.typography.font_weight())
                            .child(self.composer_input("输入第一条消息…", cx)),
                    )
                    .child(div().absolute().top(px(49.)).right(px(18.)).child(send)),
            );
        }
        if let Some(p) = self.project()
            && !p.history.is_empty()
        {
            let i = self.current.unwrap();
            let mut recent =
                col().child(label("最近会话", 14., theme_text()).font_weight(Weight::SEMIBOLD));
            for (j, r) in p.history.iter().take(5).enumerate() {
                let title = r.title.clone();
                recent = recent.child(
                    action(("recent", j), title.clone(), cx, move |a, _, cx| {
                        a.resume(i, j, cx)
                    })
                    .h(px(38.))
                    .px(px(5.))
                    .border_b_1()
                    .border_color(rgb(theme_edge()))
                    .justify_start()
                    .child(label(title, 13., theme_text()).flex_1())
                    .child("›"),
                )
            }
            body = body.child(recent);
        } else {
            let mut list = col().gap(px(6.)).pt(px(26.));
            for (i, &(_, name, _)) in TOOLS[..3].iter().enumerate() {
                let mut tool = button(name, Action::Launch(i), cx)
                    .h(px(27.))
                    .justify_start()
                    .pl(px(if i == 1 { 110.5 } else { 104. }))
                    .pr(px(38.));
                if self.loaded {
                    let hint = self.tools[i]
                        .as_deref()
                        .map(display)
                        .unwrap_or_else(|| "未找到".into());
                    tool = tool.child(
                        label(hint, 10., theme_muted())
                            .flex_1()
                            .when(self.tools[i].is_some(), |d| d.font_family(MONO)),
                    );
                }
                list = list.child(tool);
            }
            body = body.child(list);
        }
        col().size_full().child(
            col()
                .id("launcher")
                .track_scroll(&self.launch_scroll)
                .size_full()
                .overflow_y_scroll()
                .child(hero)
                .child(body),
        )
    }
}

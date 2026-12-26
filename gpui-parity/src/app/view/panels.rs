mod workspace;
use super::preferences::{caption, heading, picker_label, switch};
use super::*;

const ROOM_META_SIZE: f32 = 13.;
const ROOM_TINY_SIZE: f32 = 12.;

use crate::quartz::dial::{self, selection};
fn wheel_position(w: f32, h: f32, point: Option<(f32, f32)>) -> (f32, f32) {
    let (x, y) = point.unwrap_or((w / 2., h / 2.));
    let left = if w < 330. {
        (w - 310.) / 2.
    } else {
        (x - 155.).clamp(10., w - 320.)
    };
    let top = if h < 364. {
        (h - 344.) / 2.
    } else {
        (y - 155.).clamp(10., h - 354.)
    };
    (left, top)
}
fn input_box(
    app: &NullwaveApp,
    field: Field,
    placeholder: &'static str,
    height: f32,
    cx: &Context<NullwaveApp>,
) -> Div {
    div()
        .w_full()
        .h(px(height))
        .px(px(9.))
        .py(px(7.))
        .rounded(px(8.))
        .bg(rgb(theme_base()))
        .border_1()
        .border_color(rgb(if app.field == field {
            theme_accent()
        } else {
            theme_edge()
        }))
        .child(app.input(field, placeholder, cx))
}
fn permission_ink(status: SystemPermissionStatus) -> u32 {
    match status {
        SystemPermissionStatus::Allowed => 0x6ee7b7,
        SystemPermissionStatus::Needed => AMBER,
        _ => theme_muted(),
    }
}
fn system_permission_row(
    title: &'static str,
    detail: &'static str,
    symbol: impl IntoElement,
    status: SystemPermissionStatus,
    action_title: &'static str,
    permission: SystemPermissionAction,
    cx: &Context<NullwaveApp>,
) -> Div {
    let (status_text, status_color) = match status {
        SystemPermissionStatus::Checking => ("正在检查", theme_muted()),
        SystemPermissionStatus::Managed => ("由 macOS 管理", theme_muted()),
        SystemPermissionStatus::NotRequested => ("尚未请求", theme_muted()),
        SystemPermissionStatus::Needed => ("尚未授权", AMBER),
        SystemPermissionStatus::Allowed => ("已允许", 0x6ee7b7),
    };
    row()
        .w_full()
        .gap(px(13.))
        .min_h(px(42.))
        .child(
            row()
                .flex_none()
                .size(px(42.))
                .justify_center()
                .rounded(px(13.))
                .bg(rgba((status_color << 8) | 26))
                .child(symbol),
        )
        .child(
            col()
                .flex_1()
                .gap(px(5.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(label(title, 12., theme_text()).font_weight(Weight::SEMIBOLD))
                        .child(
                            label(status_text, 9., status_color)
                                .font_weight(Weight::MEDIUM)
                                .px(px(7.))
                                .py(px(3.))
                                .rounded_full()
                                .bg(rgba((status_color << 8) | 26)),
                        ),
                )
                .child(label(detail, 10., theme_muted()).whitespace_normal()),
        )
        .child(
            action(
                ("settings-system-permission", title.len()),
                action_title,
                cx,
                move |app, _, cx| match permission {
                    SystemPermissionAction::Refresh => app.refresh_system_permissions(cx),
                    SystemPermissionAction::RequestNotifications => {
                        app.request_system_notifications(cx)
                    }
                    _ => app.open_system_preferences(permission),
                },
            )
            .h(px(20.))
            .px(px(10.))
            .rounded(px(5.))
            .bg(theme_highlight(48))
            .child(label(action_title, 11., theme_text())),
        )
}
pub(super) fn compact_count(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.2}B", value as f64 / 1_000_000_000.)
    } else if value >= 1_000_000 {
        format!("{:.1}M", value as f64 / 1_000_000.)
    } else if value >= 1_000 {
        format!("{:.1}K", value as f64 / 1_000.)
    } else {
        value.to_string()
    }
}
fn collaboration_message_type(value: String) -> String {
    match value.as_str() {
        "request" => "请求",
        "proposal" => "提案",
        "review" => "评审",
        "challenge" => "质疑",
        "blocker" => "阻塞",
        "handoff" => "交接",
        "decision" => "决策",
        "evidence" => "证据",
        "completion" => "完成",
        "progress" => "进展",
        _ => return value,
    }
    .into()
}
fn collaboration_message_time(value: String) -> String {
    room::local_date(&value, true)
}
impl NullwaveApp {
    pub(super) fn choose_data_directory(&mut self, cx: &mut Context<Self>) {
        if self.isolated || self.data_dir_migrating {
            if self.isolated {
                self.notice = "隔离运行期间不能迁移应用数据目录".into();
            }
            cx.notify();
            return;
        }
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("迁移到此目录".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = match request.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Err(error)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.notice = format!("无法选择数据目录 · {error}");
                        cx.notify();
                    });
                    return;
                }
                Ok(Ok(None)) | Err(_) => None,
            };
            let Some(destination) = selected else { return };
            let worker = match this.update(cx, |app, cx| {
                if app.data_dir_migrating {
                    return None;
                }
                app.data_dir_migrating = true;
                app.notice = "正在迁移工作区数据…".into();
                cx.notify();
                app.scheduler.take()
            }) {
                Ok(worker) => worker,
                Err(_) => return,
            };
            let task = cx.background_spawn(async move {
                if let Some(worker) = worker {
                    worker.shutdown();
                }
                store::migrate_data_directory(&destination)
            });
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                app.data_dir_migrating = false;
                match result {
                    Ok(path) => {
                        app.data = Some(path);
                        app.notice = "应用数据目录已更改，工作区和任务调度已切换".into();
                    }
                    Err(error) => {
                        app.notice = format!("无法迁移应用数据 · {error}");
                    }
                }
                app.start_scheduler(cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn settings_page(&mut self, window: &mut Window, cx: &Context<Self>) -> Div {
        let sections = [
            (
                SettingsSection::Appearance,
                "外观",
                "主题、动态背景与预览",
                "circle.lefthalf.filled",
            ),
            (
                SettingsSection::Agents,
                "Agent 管理",
                "检测、安装与更新本机工具",
                "point.3.connected.trianglepath.dotted",
            ),
            (
                SettingsSection::Permissions,
                "权限与安全",
                "统一 Agent 模式与 macOS 权限",
                "lock.shield",
            ),
            (
                SettingsSection::Collaboration,
                "任务协作室",
                "任务完成、审批与影子审查",
                "point.3.connected.trianglepath.dotted",
            ),
            (
                SettingsSection::Workspace,
                "工作区",
                "会话、编辑器与终端",
                "macwindow",
            ),
            (
                SettingsSection::Plugins,
                "插件",
                "管理工作区扩展功能",
                "puzzlepiece.extension",
            ),
        ];
        let mut navigation = col()
            .w(px(224.))
            .flex_none()
            .h_full()
            .gap(px(6.))
            .px(px(16.))
            .pt(px(28.))
            .pb(px(18.))
            .bg(rgb(theme_panel()))
            .child(
                row()
                    .gap(px(11.))
                    .pb(px(20.))
                    .child(
                        div()
                            .size(px(38.))
                            .rounded(px(12.))
                            .bg(gpui::linear_gradient(
                                135.,
                                gpui::linear_color_stop(rgba((theme_accent() << 8) | 242), 0.),
                                gpui::linear_color_stop(rgba((theme_accent() << 8) | 122), 1.),
                            ))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.symbol("waveform.path", 15, theme_base(), 24., window)),
                    )
                    .child(
                        col()
                            .justify_center()
                            .child(label("Nullwave", 15., theme_text()).font_weight(Weight::BOLD))
                            .child(label("偏好设置", 10., theme_muted())),
                    ),
            )
            .child(label("工作台", 9., theme_muted()).px(px(12.)).pb(px(5.)));
        for (index, (section, title, detail, symbol)) in sections.into_iter().enumerate() {
            let selected = self.settings_section == section;
            navigation = navigation.child(
                action(
                    ("settings-section-parity", index),
                    title,
                    cx,
                    move |app, _, cx| {
                        app.agent_menu = None;
                        app.wechat_guide = false;
                        app.wechat.popup = wechat::Popup::None;
                        app.typography.picking = false;
                        app.focus(Field::None);
                        app.appearance.preview = None;
                        app.settings_section = section;
                        if section == SettingsSection::Agents {
                            app.refresh_agents(cx);
                        } else if section == SettingsSection::Permissions {
                            app.refresh_system_permissions(cx);
                        }
                        cx.notify();
                    },
                )
                .justify_start()
                .gap(px(11.))
                .h(px(51.))
                .px(px(11.))
                .rounded(px(14.))
                .when(selected, |d| {
                    d.bg(rgba((theme_accent() << 8) | 0x21))
                        .border_1()
                        .border_color(rgba((theme_accent() << 8) | 0x38))
                })
                .child(self.symbol(
                    symbol,
                    14,
                    if selected {
                        theme_accent()
                    } else {
                        theme_muted()
                    },
                    20.,
                    window,
                ))
                .child(
                    col()
                        .flex_1()
                        .justify_center()
                        .gap(px(3.))
                        .child(label(title, 12., theme_text()).font_weight(if selected {
                            Weight::SEMIBOLD
                        } else {
                            Weight::MEDIUM
                        }))
                        .child(label(detail, 9., theme_muted()).truncate()),
                )
                .when(selected, |d| {
                    d.child(
                        div()
                            .w(px(3.))
                            .h(px(22.))
                            .rounded_full()
                            .bg(rgb(theme_accent())),
                    )
                }),
            );
        }
        navigation = navigation.child(div().flex_1());
        navigation = navigation.child(
            row()
                .gap(px(7.))
                .px(px(12.))
                .h(px(30.))
                .rounded_full()
                .bg(rgb(blend(theme_panel(), theme_raised(), 0.55)))
                .child(div().size(px(6.)).rounded_full().bg(rgb(theme_accent())))
                .child(label("v1.2.0", 10., theme_muted()).font_family(MONO))
                .child(div().flex_1())
                .child(label("⌘,", 10., theme_muted()).font_family(MONO)),
        );

        let (title, detail) = match self.settings_section {
            SettingsSection::Appearance => ("外观", "主题、动态背景与预览"),
            SettingsSection::Agents => ("Agent 管理", "检测、安装与更新本机工具"),
            SettingsSection::Permissions => ("权限与安全", "统一 Agent 模式与 macOS 权限"),
            SettingsSection::Collaboration => ("任务协作室", "任务完成、审批与影子审查"),
            SettingsSection::Workspace => ("工作区", "会话、编辑器与终端"),
            SettingsSection::Plugins => ("插件", "管理工作区扩展功能"),
        };
        let mut page = col().flex_1().h_full().min_w(px(420.));
        page = page.child(
            col()
                .justify_center()
                .px(px(30.))
                .h(px(92.))
                .flex_none()
                .gap(px(5.))
                .child(label(title, 24., theme_text()).font_weight(Weight::BOLD))
                .child(label(detail, 12., theme_muted())),
        );
        page = page.child(
            div()
                .w_full()
                .h(px(1.))
                .flex_none()
                .bg(rgba((theme_edge() << 8) | 0xa6)),
        );
        let mut content = col()
            .id(("settings-content", self.settings_section as usize))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(17.))
            .px(px(30.))
            .py(px(25.));
        let card = || {
            col()
                .w_full()
                .flex_none()
                .gap(px(15.))
                .p(px(18.))
                .rounded(px(18.))
                .bg(preferences::surface_color())
                .border_1()
                .border_color(rgba((theme_edge() << 8) | 184))
        };
        match self.settings_section {
            SettingsSection::Appearance => {
                let follow = self.appearance.follow;
                let current = theme_palette();
                let appearance = card()
                    .child(
                        row()
                            .h(px(34.))
                            .flex_none()
                            .child(heading("外观模式", "跟随 macOS 自动切换浅色与深色外观"))
                            .child(div().flex_1())
                            .child(
                                action(
                                    "settings-follow-system",
                                    "切换系统外观跟随",
                                    cx,
                                    |app, _, cx| {
                                        app.appearance.preview = None;
                                        app.appearance.follow = !app.appearance.follow;
                                        store::set_flag(
                                            "oneFollowSystemAppearance",
                                            app.appearance.follow,
                                        );
                                        cx.notify();
                                    },
                                )
                                .gap(px(10.))
                                .child(label("跟随系统", 12., theme_text()))
                                .child(switch(follow)),
                            ),
                    )
                    .child(appearance::preview(current))
                    .child(label("暗色主题", 12., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(self.theme_grid(&[0, 2, 3, 4, 5], window, cx))
                    .child(
                        label("浅色主题", 12., theme_text())
                            .pt(px(3.))
                            .font_weight(Weight::SEMIBOLD),
                    )
                    .child(self.theme_grid(&[13, 14], window, cx));
                content = content.child(appearance);
                let scenes = [
                    ("光学极光", "✦", 0x61cdd2),
                    ("星轨回廊", "✧", 0x91b8ff),
                    ("潮汐流线", "≈", 0x63d8dc),
                    ("轨道环", "◎", 0x82d9f1),
                    ("霓虹地平线", "☼", 0xe77bdb),
                    ("流星跃迁", "✺", 0x75baff),
                ];
                let mut ambience = card()
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                col()
                                    .flex_1()
                                    .child(
                                        label("背景与动效", 15., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        if NSWorkspace::sharedWorkspace()
                                            .accessibilityDisplayShouldReduceMotion()
                                        {
                                            "macOS 已开启「减少动态效果」，动效已暂停"
                                        } else {
                                            "开启静态省电后，背景、执行信号和会话图标将静止"
                                        },
                                        10.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-static-power",
                                    "切换静态省电模式",
                                    cx,
                                    |app, _, _| {
                                        app.still = !app.still;
                                        store::set_flag("oneStill", app.still);
                                        store::set_flag("gpui.still", app.still);
                                    },
                                )
                                .gap(px(8.))
                                .child(label("静态省电", 12., theme_text()))
                                .child(switch(self.still)),
                            ),
                    )
                    .child(
                        row()
                            .h(px(104.))
                            .relative()
                            .overflow_hidden()
                            .px(px(20.))
                            .rounded(px(16.))
                            .bg(rgb(current.base))
                            .border_1()
                            .border_color(rgba((current.edge << 8) | 0xaa))
                            .child(if self.backdrop_name == "潮汐流线" {
                                crate::quartz::tidal::preview(self.backdrop_motion(window))
                            } else {
                                backdrop_scene(&self.backdrop_name, 500., 104., self.backdrop_phase)
                            })
                            .child(
                                col()
                                    .justify_center()
                                    .gap(px(5.))
                                    .child(
                                        label("NULLWAVE / AMBIENCE", 9., theme_accent())
                                            .font_family(MONO),
                                    )
                                    .child(
                                        label(
                                            if self.backdrop_name == "纯净深色" {
                                                "静谧工作区".into()
                                            } else {
                                                self.backdrop_name.clone()
                                            },
                                            20.,
                                            theme_text(),
                                        )
                                        .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label("当前桌面背景预览", 10., theme_muted())),
                            ),
                    );
                for (row_index, chunk) in scenes.chunks(3).enumerate() {
                    let mut scene_row = row().w_full().gap(px(8.));
                    for (column, (scene, symbol, accent)) in chunk.iter().copied().enumerate() {
                        let index = row_index * 3 + column;
                        let selected = self.backdrop_name == scene;
                        scene_row = scene_row.child(
                            action(
                                ("settings-scene", index),
                                format!("选择{scene}背景"),
                                cx,
                                move |app, _, cx| {
                                    app.backdrop_name = scene.to_owned();
                                    app.aurora = true;
                                    store::set_string("oneBackdrop", scene);
                                    store::set_flag("gpui.aurora", true);
                                    cx.notify();
                                },
                            )
                            .flex_1()
                            .justify_start()
                            .gap(px(8.))
                            .h(px(42.))
                            .px(px(11.))
                            .rounded(px(12.))
                            .bg(if selected {
                                rgba((accent << 8) | 0x1c)
                            } else {
                                rgba((theme_base() << 8) | 0x70)
                            })
                            .border_1()
                            .border_color(if selected {
                                rgba((accent << 8) | 0x6b)
                            } else {
                                rgba((theme_edge() << 8) | 0xb3)
                            })
                            .child(label(symbol, 16., accent))
                            .child(label(
                                scene,
                                12.,
                                if selected {
                                    theme_text()
                                } else {
                                    theme_muted()
                                },
                            )),
                        );
                    }
                    if chunk.len() < 3 {
                        scene_row = scene_row.child(div().flex_1());
                    }
                    ambience = ambience.child(scene_row);
                }
                let static_selected = self.backdrop_name == "纯净深色";
                ambience = ambience.child(
                    action(
                        "settings-static-background",
                        "使用静态背景",
                        cx,
                        |app, _, cx| {
                            app.backdrop_name = "纯净深色".into();
                            app.aurora = false;
                            store::set_string("oneBackdrop", "纯净深色");
                            store::set_flag("gpui.aurora", false);
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .h(px(28.))
                    .gap(px(7.))
                    .child(label(
                        if static_selected { "◉" } else { "◯" },
                        12.,
                        if static_selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        "使用静态背景",
                        11.,
                        if static_selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
                content = content.child(ambience);
            }
            SettingsSection::Agents => {
                let update_ids: Vec<_> = TOOLS
                    .iter()
                    .filter(|(id, _, _)| {
                        matches!(*id, "codex" | "claude")
                            && self.agent_installations.iter().any(|installation| {
                                installation.id == *id
                                    && installation.source.as_deref() == Some("npm")
                                    && installation
                                        .version
                                        .as_ref()
                                        .zip(installation.latest_version.as_ref())
                                        .is_some_and(|(installed, latest)| installed != latest)
                            })
                    })
                    .map(|(id, _, _)| *id)
                    .collect();
                let update_count = update_ids.len();
                let installed_count = TOOLS
                    .iter()
                    .filter(|(id, _, _)| {
                        *id != "shell"
                            && self
                                .agent_installations
                                .iter()
                                .any(|installation| installation.id == *id)
                    })
                    .count();
                let mut agents = card().child(
                    row()
                        .gap(px(12.))
                        .child(
                            col()
                                .gap(px(4.))
                                .child(
                                    label("Agent 管理", 17., theme_text())
                                        .font_weight(Weight::SEMIBOLD),
                                )
                                .child(label(
                                    if self.agent_checked.is_none() {
                                        "检查本机 CLI 版本与安装位置".into()
                                    } else {
                                        format!("已安装 {installed_count} 个 · 共 7 个")
                                    },
                                    11.,
                                    theme_muted(),
                                )),
                        )
                        .child(div().flex_1())
                        .when(!update_ids.is_empty(), |d| {
                            let ids_for_action = update_ids.clone();
                            d.child(
                                action(
                                    "settings-agent-update-all",
                                    "升级所有可更新 Agent",
                                    cx,
                                    move |app, _, cx| {
                                        app.update_all_agents(ids_for_action.clone(), cx)
                                    },
                                )
                                .px(px(9.))
                                .py(px(6.))
                                .rounded(px(8.))
                                .bg(rgba((theme_accent() << 8) | 0x22))
                                .child(label(
                                    format!("全部升级（{update_count}）"),
                                    10.,
                                    theme_accent(),
                                )),
                            )
                        })
                        .child(label(
                            if self.agent_scan_busy {
                                "正在检查…".to_owned()
                            } else {
                                self.agent_checked
                                    .as_ref()
                                    .map(|v| format!("上次检查 {v}"))
                                    .unwrap_or_else(|| "尚未检查".into())
                            },
                            11.,
                            theme_muted(),
                        ))
                        .child(
                            action(
                                "settings-agent-refresh",
                                "检查 Agent 版本和更新",
                                cx,
                                |a, _, cx| a.refresh_agents(cx),
                            )
                            .h(px(25.))
                            .gap(px(6.))
                            .px(px(12.))
                            .rounded(px(7.))
                            .bg(theme_highlight(39))
                            .when(self.agent_scan_busy, |d| d.opacity(0.45))
                            .child(self.symbol("arrow.clockwise", 12, theme_text(), 15., window))
                            .child(label(
                                if self.agent_scan_busy {
                                    "检测中"
                                } else {
                                    "检查更新"
                                },
                                13.,
                                theme_text(),
                            )),
                        ),
                );
                let mut table = col()
                    .w_full()
                    .rounded(px(12.))
                    .bg(rgba((theme_raised() << 8) | 122))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgba((theme_edge() << 8) | 0xaa))
                    .child(
                        row()
                            .h(px(30.))
                            .gap(px(10.))
                            .px(px(12.))
                            .bg(rgba((theme_raised() << 8) | 184))
                            .child(label("Agent", 10., theme_muted()).flex_1())
                            .child(label("版本", 10., theme_muted()).w(px(154.)))
                            .child(label("显示", 10., theme_muted()).w(px(62.)).text_center())
                            .child(label("操作", 10., theme_muted()).w(px(88.)).text_center())
                            .child(div().w(px(28.))),
                    );
                for (index, (id, name, _)) in TOOLS.into_iter().enumerate() {
                    if id == "shell" {
                        continue;
                    }
                    let visible = self.visible & (1 << index) != 0;
                    let installations: Vec<_> = self
                        .agent_installations
                        .iter()
                        .filter(|installation| installation.id == id)
                        .collect();
                    let selected_path = self.tools[index].as_ref();
                    let current = selected_path.and_then(|path| {
                        installations
                            .iter()
                            .find(|installation| installation.path.as_ref() == Some(path))
                    });
                    let update_available = current.is_some_and(|installation| {
                        installation
                            .version
                            .as_ref()
                            .zip(installation.latest_version.as_ref())
                            .is_some_and(|(installed, latest)| installed != latest)
                    });
                    if index > 0 {
                        table = table.child(
                            div()
                                .h(px(1.))
                                .ml(px(56.))
                                .bg(rgba((theme_edge() << 8) | 0x66)),
                        );
                    }
                    let ink = if index == 0 {
                        theme_accent()
                    } else {
                        dial::COLORS[index]
                    };
                    let name = if id == "codex" { "Codex" } else { name };
                    let mut tool_row =
                        row()
                            .h(px(51.))
                            .gap(px(10.))
                            .px(px(12.))
                            .child(
                                row().size(px(32.)).flex_none().justify_center().child(
                                    self.art.element(Art::Tool(index, ink), 26., 26., window),
                                ),
                            )
                            .child(
                                col()
                                    .flex_1()
                                    .justify_center()
                                    .gap(px(3.))
                                    .child(
                                        row()
                                            .gap(px(7.))
                                            .child(
                                                label(name, 12., theme_text())
                                                    .font_weight(Weight::SEMIBOLD),
                                            )
                                            .when(current.is_some(), |d| {
                                                d.child(
                                                    label(
                                                        current
                                                            .and_then(|installation| {
                                                                installation.source.as_deref()
                                                            })
                                                            .unwrap_or("本机"),
                                                        8.,
                                                        theme_muted(),
                                                    )
                                                    .px(px(5.))
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(rgba((theme_edge() << 8) | 0xcc)),
                                                )
                                            }),
                                    )
                                    .child(label(
                                        selected_path
                                            .map(|path| launch::display(path))
                                            .unwrap_or_else(|| {
                                                self.agent_status
                                                    .get(id)
                                                    .cloned()
                                                    .unwrap_or_else(|| "尚未安装".into())
                                            }),
                                        10.,
                                        theme_muted(),
                                    )),
                            );
                    let version = current
                        .and_then(|installation| installation.version.as_deref())
                        .map(|version| format!("v{version}"))
                        .unwrap_or_else(|| {
                            if installations.is_empty() {
                                "—".into()
                            } else {
                                "版本未知".into()
                            }
                        });
                    let latest = current
                        .and_then(|installation| installation.latest_version.as_deref())
                        .map(|version| format!("新版 v{version}"));
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-version", index),
                            format!("查看 {name} 安装版本"),
                            cx,
                            move |app, _, _| {
                                if app
                                    .agent_installations
                                    .iter()
                                    .filter(|r| r.id == id)
                                    .count()
                                    > 1
                                {
                                    app.agent_menu = Some((index, true))
                                }
                            },
                        )
                        .justify_start()
                        .w(px(154.))
                        .h(px(42.))
                        .when(installations.len() > 1, |d| {
                            d.child(label("⌄", 10., theme_accent()))
                        })
                        .child(
                            col()
                                .justify_center()
                                .gap(px(2.))
                                .child(
                                    label(
                                        version,
                                        11.,
                                        if current.is_some() {
                                            theme_text()
                                        } else {
                                            theme_muted()
                                        },
                                    )
                                    .font_family(MONO),
                                )
                                .when(update_available, |d| {
                                    d.child(label(latest.unwrap_or_default(), 9., AMBER))
                                }),
                        ),
                    );
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-parity", index),
                            format!("在 Agent 选择器中显示 {name}"),
                            cx,
                            move |app, _, _| {
                                app.visible ^= 1 << index;
                                let value = TOOLS
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, (id, _, _))| *id != "shell")
                                    .filter(|(i, _)| app.visible & (1 << i) != 0)
                                    .map(|(_, tool)| tool.0)
                                    .collect::<Vec<_>>()
                                    .join(",");
                                store::set_string("gpui.agents", &value);
                                store::set_string("nullwave.agent.visible", &value);
                            },
                        )
                        .justify_center()
                        .w(px(62.))
                        .h(px(32.))
                        .child(switch(visible)),
                    );
                    if self.agent_busy.contains_key(id) || self.agent_checks.contains_key(id) {
                        tool_row = tool_row.child(
                            row()
                                .w(px(88.))
                                .gap(px(7.))
                                .justify_center()
                                .child(self.symbol(
                                    "progress.indicator",
                                    13,
                                    theme_muted(),
                                    16.,
                                    window,
                                ))
                                .child(
                                    action(
                                        ("cancel-agent-operation", index),
                                        format!("取消 {name} 操作"),
                                        cx,
                                        move |a, _, _| a.cancel_agent(id),
                                    )
                                    .rounded(px(5.))
                                    .px(px(10.))
                                    .h(px(20.))
                                    .bg(theme_highlight(48))
                                    .child(label(
                                        "取消",
                                        11.,
                                        theme_text(),
                                    )),
                                ),
                        );
                    } else if installations.is_empty() || update_available {
                        tool_row = tool_row.child(
                            row().w(px(88.)).justify_center().child(
                                action(
                                    ("settings-agent-install", index),
                                    if installations.is_empty() {
                                        format!("安装 {name}")
                                    } else {
                                        format!("升级 {name}")
                                    },
                                    cx,
                                    move |app, _, cx| app.install_agent_tool(id, cx),
                                )
                                .justify_center()
                                .px(px(10.))
                                .h(px(20.))
                                .rounded(px(7.))
                                .bg(if update_available {
                                    rgba((theme_accent() << 8) | 0x2e)
                                } else {
                                    theme_highlight(48)
                                })
                                .child(label(
                                    if installations.is_empty() {
                                        "安装"
                                    } else {
                                        "升级"
                                    },
                                    10.,
                                    if update_available {
                                        theme_accent()
                                    } else {
                                        theme_text()
                                    },
                                )),
                            ),
                        );
                    } else {
                        tool_row = tool_row
                            .child(label("已安装", 10., theme_muted()).w(px(88.)).text_center());
                    }
                    tool_row = tool_row.child(
                        action(
                            ("settings-agent-add-path", index),
                            format!("更多 {name} 操作"),
                            cx,
                            move |app, _, _| app.agent_menu = Some((index, false)),
                        )
                        .justify_center()
                        .w(px(28.))
                        .h(px(30.))
                        .child(self.symbol("ellipsis", 14, theme_text(), 17., window))
                        .child(self.symbol(
                            "chevron.down",
                            8,
                            theme_text(),
                            10.,
                            window,
                        )),
                    );
                    table = table.child(tool_row);
                }
                agents = agents.child(table);
                content = content.child(agents);
            }
            SettingsSection::Permissions => {
                let mode = store::string("nullwave.agents.permissionMode")
                    .unwrap_or_else(|| "toolDefault".into());
                let choices = [
                    (
                        "toolDefault",
                        "遵循工具默认",
                        "沿用 Agent 自身的安全策略和确认流程。",
                    ),
                    (
                        "workspace",
                        "工作区读写",
                        "启用 CLI 提供的工作区写入或自动接受编辑策略。",
                    ),
                    (
                        "unrestricted",
                        "全部允许",
                        "对支持的 CLI 关闭确认或沙箱限制。",
                    ),
                ];
                let mut choices_row = row().gap(px(9.));
                for (value, name, detail) in choices {
                    let selected = mode == value;
                    choices_row = choices_row.child(
                        action(value, name, cx, move |_, _, _| {
                            store::set_string("nullwave.agents.permissionMode", value)
                        })
                        .flex_1()
                        .flex_col()
                        .justify_start()
                        .items_start()
                        .gap(px(9.))
                        .h(px(119.))
                        .p(px(11.))
                        .rounded(px(13.))
                        .border_1()
                        .border_color(if selected {
                            rgba((theme_accent() << 8) | 184)
                        } else {
                            rgba((theme_edge() << 8) | 179)
                        })
                        .bg(if selected {
                            rgba((theme_accent() << 8) | 23)
                        } else {
                            rgba((theme_base() << 8) | 140)
                        })
                        .child(self.symbol(
                            if selected {
                                "checkmark.circle.fill"
                            } else {
                                "circle"
                            },
                            14,
                            if selected {
                                theme_accent()
                            } else {
                                theme_muted()
                            },
                            17.,
                            window,
                        ))
                        .child(label(name, 12., theme_text()).font_weight(Weight::SEMIBOLD))
                        .child(
                            div()
                                .text_size(px(10.))
                                .line_height(px(13.))
                                .text_color(rgb(theme_muted()))
                                .child(detail),
                        ),
                    );
                }
                let policy=card().child(row().gap(px(13.)).child(row().size(px(46.)).rounded(px(14.)).bg(rgba((theme_accent()<<8)|31)).justify_center().child(self.symbol("lock.shield.fill",21,theme_accent(),26.,window)))
                    .child(heading("统一 Agent 权限","一个模式应用到所有 Agent，按各 CLI 支持的参数执行。")))
                    .child(choices_row).child(label("工作区读写会为 Codex 启用项目沙箱，为 Claude Code 启用 acceptEdits。没有等效模式的 CLI 会保留自身默认策略。",10.,theme_muted()));
                let allowed = self.notification_permission == SystemPermissionStatus::Allowed
                    && self.screen_capture_permission == SystemPermissionStatus::Allowed;
                let ask = self.notification_permission == SystemPermissionStatus::NotRequested;
                let line = || {
                    div()
                        .ml(px(55.))
                        .h(px(1.))
                        .bg(rgba((theme_edge() << 8) | 140))
                };
                let system = card()
                    .child(
                        row()
                            .gap(px(8.))
                            .child(heading("系统权限", "通知、文件访问和屏幕采集"))
                            .child(div().flex_1())
                            .child(div().rounded_full().size(px(6.)).bg(rgb(if allowed {
                                0x4ade80
                            } else {
                                AMBER
                            })))
                            .child(label(
                                if allowed {
                                    "通知与屏幕已授权"
                                } else {
                                    "按需授权"
                                },
                                10.,
                                theme_muted(),
                            ))
                            .child(
                                button(
                                    "重新检查系统权限",
                                    Action::SystemPermission(SystemPermissionAction::Refresh),
                                    cx,
                                )
                                .size(px(22.))
                                .child(self.symbol(
                                    "arrow.clockwise",
                                    11,
                                    theme_muted(),
                                    15.,
                                    window,
                                )),
                            ),
                    )
                    .child(system_permission_row(
                        "通知",
                        "任务完成或需要确认时推送提醒",
                        self.symbol(
                            "bell",
                            16,
                            permission_ink(self.notification_permission),
                            22.,
                            window,
                        ),
                        self.notification_permission,
                        if ask { "请求授权" } else { "前往设置" },
                        if ask {
                            SystemPermissionAction::RequestNotifications
                        } else {
                            SystemPermissionAction::OpenNotifications
                        },
                        cx,
                    ))
                    .child(line())
                    .child(system_permission_row(
                        "文件访问",
                        "完全磁盘访问状态无法通过 macOS 公开接口读取，受保护文件需要访问时再授权。",
                        self.symbol("folder", 16, theme_muted(), 22., window),
                        SystemPermissionStatus::Managed,
                        "完全磁盘访问",
                        SystemPermissionAction::OpenFiles,
                        cx,
                    ))
                    .child(line())
                    .child(system_permission_row(
                        "屏幕与系统音频录制",
                        "截图分析和屏幕内容采集需要此权限。",
                        self.symbol(
                            "viewfinder",
                            16,
                            permission_ink(self.screen_capture_permission),
                            22.,
                            window,
                        ),
                        self.screen_capture_permission,
                        "前往设置",
                        SystemPermissionAction::OpenScreenCapture,
                        cx,
                    ));
                content = content.child(policy).child(system);
            }
            SettingsSection::Collaboration => {
                let mut policy = card().child(
                    row()
                        .gap(px(12.))
                        .child(
                            row()
                                .size(px(46.))
                                .rounded(px(14.))
                                .justify_center()
                                .bg(rgba((theme_accent() << 8) | 28))
                                .child(self.symbol(
                                    "point.3.connected.trianglepath.dotted",
                                    18,
                                    theme_accent(),
                                    26.,
                                    window,
                                )),
                        )
                        .child(heading(
                            "任务协作室策略",
                            "控制多 Agent 任务的完成方式、审查角色和人工介入。",
                        )),
                );
                for (key, name, detail, fallback) in [
                    (
                        "nullwave.collaboration.finalConfirmation",
                        "主任务最终确认",
                        "默认要求用户在正式任务收敛后确认完成。",
                        true,
                    ),
                    (
                        "nullwave.collaboration.autoComplete",
                        "低风险自动完成",
                        "仅在任务风险和其他策略均满足条件时生效。",
                        false,
                    ),
                    (
                        "nullwave.collaboration.shadowReview",
                        "安全与发布影子审查",
                        "安全和发布任务默认加入独立审查 Agent。",
                        true,
                    ),
                ] {
                    let enabled = store::flag(key, fallback);
                    policy = policy.child(
                        action(key, name, cx, move |app, _, cx| {
                            store::set_flag(key, !enabled);
                            app.sync_collaboration_policy(cx);
                        })
                        .justify_between()
                        .h(px(39.))
                        .child(caption(name, detail))
                        .child(switch(enabled)),
                    );
                }
                let approvals = [
                    ("file_write", "文件写入", "共享目录或敏感路径的写入请求。"),
                    ("command", "命令执行", "构建、测试、脚本和其他终端命令。"),
                    ("network", "网络访问", "需要网络或外部资料的工具调用。"),
                    ("credential", "凭据访问", "读取、使用或传递访问凭据。"),
                    (
                        "external_channel",
                        "外部渠道",
                        "向微信或其他外部渠道发送信息。",
                    ),
                    ("publish", "发布", "合并、发布或改变外部环境的动作。"),
                    ("delete", "删除", "删除文件、任务或外部资源的动作。"),
                    (
                        "budget",
                        "预算超限",
                        "费用、调用、运行时长、并发或工具次数达到设置值。",
                    ),
                    ("conflict", "协作冲突", "任务、产物或工作区发生并发冲突。"),
                ];
                let mut rules = card()
                    .child(label("人工收件箱类别", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "每一类操作都可以单独进入人工收件箱，项目和任务可以覆盖这些默认值。",
                        12.,
                        theme_muted(),
                    ));
                for (index, (key, name, detail)) in approvals.into_iter().enumerate() {
                    let pref = format!("nullwave.collaboration.approval.{key}");
                    let value = store::string(&pref).unwrap_or_else(|| {
                        if key == "file_write" {
                            "allow".into()
                        } else {
                            "approval".into()
                        }
                    });
                    let options = [
                        ("allow", "允许"),
                        ("approval", "请求批准"),
                        ("deny", "拒绝"),
                    ];
                    let current = options.iter().position(|(v, _)| v == &value).unwrap_or(1);
                    rules = rules.child(
                        row().h(px(39.)).child(caption(name, detail)).child(
                            action(
                                ("settings-approval", index),
                                format!("{name}策略"),
                                cx,
                                move |app, window, cx| {
                                    let pref = pref.clone();
                                    app.popup_options(
                                        window,
                                        cx,
                                        current,
                                        options.iter().map(|(_, name)| name.to_string()).collect(),
                                        move |a, i, cx| {
                                            store::set_string(&pref, options[i].0);
                                            a.sync_collaboration_policy(cx);
                                        },
                                    );
                                },
                            )
                            .child(picker_label(options[current].1, 100.))
                            .mr(px(14.)),
                        ),
                    );
                }
                let budget_fields = [
                    (0, "模型费用", "不限制", "美元"),
                    (1, "模型调用次数", "不限制", "次"),
                    (2, "运行时长", "不限制", "秒"),
                    (3, "同时运行的 Agent", "不限制", "个"),
                    (4, "协作工具调用次数", "不限制", "次"),
                ];
                let mut budget = card()
                    .child(label("运行预算", 13., theme_text()).font_weight(Weight::SEMIBOLD))
                    .child(label(
                        "留空表示不限制。运行期间持续检查时长和可用的模型费用估算，结束时校正累计用量。工具次数统计协作工具和 Codex 报告的原生工具调用。",
                        11.,
                        theme_muted(),
                    ));
                for (index, name, placeholder, suffix) in budget_fields {
                    budget = budget.child(
                        row()
                            .h(px(36.))
                            .gap(px(10.))
                            .child(label(name, 11., theme_text()).flex_1())
                            .child(
                                div()
                                    .w(px(112.))
                                    .h(px(28.))
                                    .px(px(8.))
                                    .rounded(px(7.))
                                    .bg(rgb(theme_base()))
                                    .border_1()
                                    .border_color(rgb(theme_edge()))
                                    .child(self.input(
                                        Field::CollaborationBudget(index),
                                        placeholder,
                                        cx,
                                    )),
                            )
                            .child(label(suffix, 10., theme_muted()).w(px(30.))),
                    );
                }
                let on_limit = [
                    ("approval", "请求批准"),
                    ("pause", "暂停任务"),
                    ("deny", "拒绝启动"),
                ];
                budget = budget.child(
                    row()
                        .h(px(38.))
                        .gap(px(5.))
                        .child(label("达到限制后", 11., theme_text()).flex_1())
                        .children(on_limit.into_iter().enumerate().map(
                            |(index, (value, title))| {
                                let selected = self.collaboration_budget_on_limit == value;
                                action(
                                    ("settings-budget-limit", index),
                                    title,
                                    cx,
                                    move |app, _, cx| {
                                        app.collaboration_budget_on_limit = value.into();
                                        store::set_string(
                                            "nullwave.collaboration.budget.onLimit",
                                            value,
                                        );
                                        app.sync_collaboration_policy(cx);
                                    },
                                )
                                .px(px(8.))
                                .h(px(26.))
                                .rounded(px(7.))
                                .bg(if selected {
                                    rgba((theme_accent() << 8) | 0x22)
                                } else {
                                    rgba((theme_edge() << 8) | 0x88)
                                })
                                .child(label(
                                    title,
                                    9.,
                                    if selected {
                                        theme_accent()
                                    } else {
                                        theme_muted()
                                    },
                                ))
                            },
                        )),
                );
                let scale = card()
                    .child(
                        row()
                            .child(
                                col()
                                    .flex_1()
                                    .child(
                                        label("协作规模", 13., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "任务层级、Agent 数量和并发不设产品默认上限。资源背压由机器能力和用户预算策略处理。",
                                        10.,
                                        theme_muted(),
                                    )),
                            )
                            .child(label("∞ 无默认上限", 10., theme_accent())),
                    );
                content = content
                    .child(policy)
                    .child(rules)
                    .child(budget)
                    .child(scale);
            }
            SettingsSection::Workspace => {
                content = content.child(self.workspace_options(cx));
            }
            SettingsSection::Plugins => {
                let gitlens = store::flag("nullwave.plugin.gitLens.enabled", false);
                let gitlens_open = self.plugin_open[0];
                content = content.gap(px(15.));
                let mut plugin = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "point.3.connected.trianglepath.dotted",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("GitLens", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "在文件与 Git 历史之间建立关联",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-gitlens-toggle",
                                    "启用或禁用 GitLens",
                                    cx,
                                    |app, _, cx| {
                                        let enabled =
                                            store::flag("nullwave.plugin.gitLens.enabled", false);
                                        app.set_gitlens_preference("enabled", !enabled, cx);
                                    },
                                )
                                .w(px(42.))
                                .h(px(30.))
                                .flex_none()
                                .child(switch(gitlens)),
                            )
                            .child(
                                action(
                                    "settings-gitlens-expand",
                                    if gitlens_open {
                                        "收起 GitLens 设置"
                                    } else {
                                        "展开 GitLens 设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[0] = !app.plugin_open[0];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if gitlens_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if gitlens_open {
                    let mut options = col().gap(px(10.)).when(!gitlens, |d| d.opacity(0.5));
                    for (key, name, detail) in [
                        ("blame", "当前行提交信息", "显示所选行的提交作者和说明"),
                        ("history", "文件提交历史", "查看文件的历史版本"),
                        ("graph", "提交图", "浏览分支与提交关系"),
                        ("compare", "提交比较", "比较两个提交之间的差异"),
                        ("changes", "工作区改动审阅", "按文件审阅当前未提交改动"),
                    ] {
                        let pref = format!("nullwave.plugin.gitLens.{key}");
                        let enabled = store::flag(&pref, true);
                        options = options.child(
                            action(pref.clone(), name, cx, move |app, _, cx| {
                                if gitlens {
                                    app.set_gitlens_preference(key, !enabled, cx)
                                }
                            })
                            .justify_start()
                            .h(px(39.))
                            .child(caption(name, detail))
                            .child(switch(enabled)),
                        );
                    }
                    plugin = plugin
                        .child(div().h(px(1.)).w_full().bg(rgb(theme_edge())))
                        .child(options);
                }
                let language_server_open = self.plugin_open[2];
                let mut language_server_plugin = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "chevron.left.forwardslash.chevron.right",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("语言服务器", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "分别管理 Rust、Go 和 Python 的代码跳转服务",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(
                                action(
                                    "settings-language-server-expand",
                                    if language_server_open {
                                        "收起语言服务器设置"
                                    } else {
                                        "展开语言服务器设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[2] = !app.plugin_open[2];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if language_server_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if language_server_open {
                    let mut options = col().gap(px(2.));
                    for language in lsp::Language::ALL {
                        let enabled = self.language_server.enabled(language);
                        let status = self.language_server.status(language).label();
                        let toggle_language = language;
                        let detail_language = language.display_name();
                        let toggle_id = format!(
                            "settings-language-server-{}-toggle",
                            language.display_name().to_ascii_lowercase()
                        );
                        options = options.child(
                            row()
                                .h(px(48.))
                                .gap(px(9.))
                                .items_center()
                                .child(
                                    col()
                                        .flex_1()
                                        .gap(px(3.))
                                        .child(
                                            label(detail_language, 11., theme_text())
                                                .font_weight(Weight::MEDIUM),
                                        )
                                        .child(label(status, 9.5, theme_muted())),
                                )
                                .child(
                                    action(
                                        toggle_id,
                                        format!("启用或禁用 {detail_language} 语言服务器"),
                                        cx,
                                        move |app, _, cx| {
                                            app.set_language_server_enabled_for(
                                                toggle_language,
                                                !app.language_server.enabled(toggle_language),
                                                cx,
                                            );
                                        },
                                    )
                                    .w(px(42.))
                                    .h(px(30.))
                                    .flex_none()
                                    .child(switch(enabled)),
                                ),
                        );
                    }
                    if let Some(project) = self.project()
                        && let Some(document) = project.browser.document.as_ref()
                        && let Some(language) = lsp::Language::for_path(&document.path)
                        && matches!(
                            self.language_server.status(language),
                            lsp::Status::Failed(_)
                        )
                    {
                        let root = project.root.clone();
                        let retry_language = language;
                        options = options.child(
                            action(
                                "settings-language-server-retry",
                                "重新启动当前语言服务器",
                                cx,
                                move |app, _, cx| {
                                    app.retry_language_server(&root, retry_language, cx);
                                },
                            )
                            .h(px(30.))
                            .px(px(8.))
                            .child(label(
                                "重新启动当前语言服务器",
                                10.,
                                theme_accent(),
                            )),
                        );
                    }
                    language_server_plugin = language_server_plugin
                        .child(div().h(px(1.)).w_full().bg(rgb(theme_edge())))
                        .child(options)
                        .child(label(
                            "打开 .rs、.go、.py 或 .pyi 文件后按 F12。首次使用前需安装对应语言服务器。",
                            10.,
                            theme_muted(),
                        ));
                }
                let enabled = self.wechat.enabled;
                let wechat_open = self.plugin_open[1];
                let mut wechat_card = card()
                    .rounded(px(14.))
                    .gap(px(14.))
                    .py(px(13.))
                    .px(px(17.))
                    .child(
                        row()
                            .gap(px(12.))
                            .child(
                                div()
                                    .w(px(38.))
                                    .h(px(38.))
                                    .rounded(px(11.))
                                    .bg(rgba((theme_accent() << 8) | 0x1c))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(self.symbol(
                                        "bubble.left.and.bubble.right.fill",
                                        18,
                                        theme_accent(),
                                        28.,
                                        window,
                                    )),
                            )
                            .child(
                                col()
                                    .gap(px(4.))
                                    .flex_1()
                                    .child(
                                        label("微信 ClawBot", 14., theme_text())
                                            .font_weight(Weight::SEMIBOLD),
                                    )
                                    .child(label(
                                        "仅限绑定账号私聊 · 沿用本机 Agent 权限",
                                        11.,
                                        theme_muted(),
                                    )),
                            )
                            .child(self.wechat_header_actions(window, cx))
                            .child(
                                action(
                                    "settings-wechat-toggle",
                                    "启用或禁用微信 ClawBot",
                                    cx,
                                    |a, _, cx| a.toggle_wechat(cx),
                                )
                                .w(px(42.))
                                .h(px(30.))
                                .flex_none()
                                .child(switch(enabled)),
                            )
                            .child(
                                action(
                                    "settings-wechat-expand",
                                    if wechat_open {
                                        "收起微信 ClawBot 设置"
                                    } else {
                                        "展开微信 ClawBot 设置"
                                    },
                                    cx,
                                    |app, _, cx| {
                                        app.plugin_open[1] = !app.plugin_open[1];
                                        cx.notify();
                                    },
                                )
                                .size(px(30.))
                                .rounded_full()
                                .bg(rgba((theme_base() << 8) | 140))
                                .child(self.symbol(
                                    if wechat_open {
                                        "chevron.up"
                                    } else {
                                        "chevron.down"
                                    },
                                    10,
                                    theme_muted(),
                                    14.,
                                    window,
                                )),
                            ),
                    );
                if wechat_open {
                    wechat_card = wechat_card
                        .child(div().h(px(1.)).w_full().bg(rgba((theme_edge() << 8) | 140)))
                        .child(self.wechat_details(window, cx));
                }
                content = content
                    .child(plugin)
                    .child(language_server_plugin)
                    .child(wechat_card);
            }
        }
        let page = page.child(content);
        let mut result = row()
            .relative()
            .w_full()
            .h_full()
            .child(navigation)
            .child(
                div()
                    .w(px(1.))
                    .h_full()
                    .bg(rgba((theme_edge() << 8) | 0xb3)),
            )
            .child(page);
        if self.settings_section == SettingsSection::Agents
            && let Some((index, versions)) = self.agent_menu
        {
            result = result.child(self.agent_actions(index, versions, cx));
        }
        if self.settings_section == SettingsSection::Plugins
            && let Some(popover) = self.wechat_popover(window, cx)
        {
            result = result.child(popover);
        }
        result
    }

    fn wheel(&mut self, w: f32, h: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let (left, top) = wheel_position(w, h, self.wheel_origin);
        let tools = visible_tools(self.visible);
        let count = tools.len();
        let hit = move |p: gpui::Point<gpui::Pixels>| {
            selection(
                f32::from(p.x) - left - 155.,
                f32::from(p.y) - top - 155.,
                count,
            )
        };
        let pad = dial::PADDING as f32;
        let extent = 310. + pad * 2.;
        let model = dial::Dial {
            visible: self.visible,
            selected: self.tool_cursor,
            project: self.project().map(|p| p.name.clone()).unwrap_or_default(),
            installed: self
                .tools
                .iter()
                .enumerate()
                .fold(0, |mask, (i, path)| mask | ((path.is_some() as u8) << i)),
        };
        let mut face = at(left, top)
            .w(px(310.))
            .h(px(310.))
            .rounded_full()
            .occlude()
            .on_mouse_move(cx.listener(move |a, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some(i) = hit(e.position)
                    && i != a.tool_cursor
                {
                    a.tool_cursor = i;
                    cx.notify()
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |a, e: &gpui::MouseUpEvent, _, cx| {
                    if let Some(i) = hit(e.position) {
                        a.choose_tool(i, cx);
                        cx.stop_propagation();
                    }
                }),
            );
        let art = Art::Dial(model);
        if self.art.popup.active() {
            self.art
                .popup
                .paint(art, (left - pad, top - pad), (extent, extent));
        } else {
            face = face.child(at(-pad, -pad).child(self.art.element(art, extent, extent, window)));
        }
        for (i, &tool) in tools.iter().enumerate() {
            let (x, y) = dial::item_center(i, count);
            let name = TOOLS[tool].1;
            face = face.child(
                at(116. + x as f32, 136. + y as f32)
                    .id(("wheel-option", i))
                    .role(Role::Button)
                    .aria_label(format!("启动 {name}，快捷键 {}", i + 1))
                    .w(px(78.))
                    .h(px(38.))
                    .when(self.tools[tool].is_some(), |d| d.cursor_pointer()),
            );
        }
        face.child(
            at(105.5, 105.5).child(
                button("新建 Codex 工作台会话", Action::NewChat, cx)
                    .size(px(99.))
                    .rounded_full(),
            ),
        )
        .child(
            at(37.5, 315.).occlude().w(px(235.5)).h(px(24.)).child(
                at(179.5, 0.).child(
                    button("关闭工具轮盘", Action::Panel(Panel::Tools), cx)
                        .w(px(45.))
                        .h(px(24.)),
                ),
            ),
        )
    }
    fn command_panel(&mut self, w: f32, h: f32, window: &mut Window, cx: &Context<Self>) -> Div {
        let width = (w - 32.).min(596.);
        let height = (h - 44.).min(446.);
        let top = (h - 458.).clamp(12., 83.);
        let mut model = self.palette();
        let view_height = height - palette::LIST_TOP - palette::FOOTER;
        let scale = window.scale_factor();
        model.offset = (model
            .offset
            .clamp(0., (model.content_height - view_height).max(0.))
            * scale)
            .round()
            / scale;
        let mut list = col()
            .id("command-list")
            .absolute()
            .left_0()
            .right_0()
            .top(px(palette::LIST_TOP))
            .h(px(view_height))
            .overflow_y_scroll()
            .track_scroll(&self.command_scroll);
        let mut rows = div()
            .relative()
            .w_full()
            .h(px(model.content_height))
            .flex_none();
        for (position, choice) in model.choices.iter().enumerate() {
            let command = palette::COMMANDS[choice.index];
            rows = rows.child(
                at(8., choice.top + 1.5)
                    .right(px(8.))
                    .h(px(36.))
                    .id(("command", choice.index))
                    .role(Role::Button)
                    .aria_label(format!("{} {}", command.name, command.key))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |app, hover: &bool, _, cx| {
                        if *hover {
                            app.command_hover = Some(position)
                        } else if app.command_hover == Some(position) {
                            app.command_hover = None
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.act(command.action, cx);
                        cx.stop_propagation();
                    })),
            );
        }
        list = list.child(rows);
        let left = (w - width) * 0.5;
        let mut panel = at(left, top).occlude().w(px(width)).h(px(height));
        let dims = (width + 96., height + 96.);
        if self.art.popup.active() {
            let field_width = width - 73. - if model.choices.len() < 10 { 18.5 } else { 24.5 };
            self.art
                .popup
                .paint(Art::Palette(model), (left - 48., top - 48.), dims);
            self.art
                .popup
                .query(field_width, &self.command, self.selected(), &self.marked);
        } else {
            panel = panel.child(at(-48., -48.).child(self.art.element(
                Art::Palette(model),
                dims.0,
                dims.1,
                window,
            )));
        }
        panel
            .child(
                at(47., 15.)
                    .right(px(58.))
                    .h(px(17.))
                    .flex()
                    .text_size(px(14.))
                    .child(self.input(Field::Command, palette::HINT, cx)),
            )
            .child(list)
    }
    pub(super) fn overlay(
        &mut self,
        panel: Panel,
        w: f32,
        h: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let room_panel = panel == Panel::Room;
        let mut shade = div()
            .absolute()
            .inset_0()
            .occlude()
            // Match the sRGB bytes used by Core Animation after premultiplication.
            .bg(
                if room_panel || self.art.popup.active() || panel == Panel::Resources {
                    rgba(0)
                } else if panel == Panel::Scheduled {
                    rgba(0x0000001f)
                } else if matches!(panel, Panel::Overview | Panel::Usage | Panel::Room) {
                    rgba(0x00000038)
                } else if panel == Panel::Tools {
                    rgba(0x00000069)
                } else if matches!(
                    panel,
                    Panel::Prompts
                        | Panel::NewProject
                        | Panel::Summary
                        | Panel::SessionUsage
                        | Panel::SessionMenu
                        | Panel::ProjectMenu
                ) {
                    rgba(0)
                } else {
                    if theme_palette().light {
                        rgba(0x0000002e)
                    } else {
                        gpui::Rgba {
                            r: 5. / 140.,
                            g: 6. / 140.,
                            b: 8. / 140.,
                            a: 140. / 255.,
                        }
                    }
                },
            )
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |a, _, _, cx| {
                    if room_panel {
                        a.room_form = false;
                        a.room_invite_form = false;
                        a.room_template_editing = false;
                        a.room_model_picker_open = false;
                        a.focus(Field::None);
                    } else {
                        a.act(Action::Panel(panel), cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        shade = self.mask_panels(shade, 1, cx);
        if panel == Panel::Tools {
            return shade.child(self.wheel(w, h, window, cx));
        }
        if panel == Panel::Resources {
            return shade.child(self.resource_card(w, h, cx));
        }
        if panel == Panel::Summary {
            return shade.child(self.summary_view(h, window, cx));
        }
        if panel == Panel::SessionUsage {
            return shade.child(self.session_usage_view(w, window, cx));
        }
        if panel == Panel::Handoff {
            return shade.child(self.handoff_view(w, h, window, cx));
        }
        if panel == Panel::SessionMenu {
            return self.session_menu_view(shade, w, h, window, cx);
        }
        if panel == Panel::ProjectMenu {
            return self.project_menu_view(shade, w, h, cx);
        }
        if panel == Panel::Rename {
            return shade.child(self.rename_view(w, h, window, cx));
        }
        if panel == Panel::NewProject {
            return self.project_launcher(shade, w, window, cx);
        }
        if panel == Panel::Archive {
            return self.archive_panel(shade, w, h, window, cx);
        }
        if panel == Panel::Prompts {
            return shade.child(self.prompt_drawer(w, window, cx));
        }
        if panel == Panel::Scheduled {
            return self.schedule_page(shade, w, h, window, cx);
        }
        if panel == Panel::Commands {
            return shade.child(self.command_panel(w, h, window, cx));
        }
        if panel == Panel::Room && !self.room_form && !self.room_invite_form {
            let layout = Layout::new(self, w, h);
            return col()
                .absolute()
                .occlude()
                .top(px(44.))
                .right(px(6.))
                .w(px(layout.width))
                .h(px((h - 78.).max(1.)))
                .overflow_hidden()
                .bg(rgb(theme_base()))
                .child(self.room_workspace(layout.width, window, cx));
        }
        let layout = Layout::new(self, w, h);
        let frame = col()
            .absolute()
            .occlude()
            .top(px(44.))
            .right(px(6.))
            .w(px(layout.width))
            .h(px((h - 78.).max(1.)))
            .when(!room_panel, |d| d.rounded(px(16.)))
            .overflow_hidden()
            .bg(rgb(if panel == Panel::Room {
                theme_base()
            } else {
                theme_panel()
            }))
            .when(!room_panel, |d| {
                d.border_1().border_color(rgb(theme_edge())).shadow(vec![
                    gpui::BoxShadow::new(px(0.), px(-12.), rgba(0x00000061).into())
                        .blur_radius(px(24.)),
                ])
            });
        let mut list = col()
            .id("panel-rows")
            .overflow_y_scroll()
            .flex_1()
            .gap(px(6.));
        match panel {
            Panel::Overview => {
                list = list
                    .track_scroll(&self.overview_scroll)
                    .child(self.overview_page(layout.width, window, cx));
            }
            Panel::Usage => {
                list = list.child(self.usage_page(layout.width, window, cx));
            }
            Panel::Room => {}
            _ => unreachable!(),
        }
        shade = shade.child(if panel == Panel::Room {
            frame.child(self.room_workspace(layout.width, window, cx))
        } else {
            frame.child(list)
        });
        if panel == Panel::Room && self.room_form {
            const ARTIFACTS: [(&str, &str); 9] = [
                ("requirement", "需求"),
                ("architecture", "架构"),
                ("code_change", "代码变更"),
                ("test_report", "测试报告"),
                ("security_report", "安全报告"),
                ("research", "研究"),
                ("release", "发布"),
                ("retrospective", "复盘"),
                ("generic", "其他交付"),
            ];
            let form_height = (h - 40.).min(if self.room_formal { 670. } else { 500. });
            let mut form = col()
                .id("room-task-composer")
                .w(px(560.))
                .h(px(form_height))
                .overflow_y_scroll()
                .gap(px(13.))
                .p(px(22.))
                .rounded(px(16.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .child(
                            label("创建协作任务", 17., theme_text())
                                .font_weight(Weight::SEMIBOLD),
                        )
                        .child(div().flex_1())
                        .child(
                            action("room-form-close", "取消", cx, |app, _, cx| {
                                app.room_form = false;
                                app.focus(Field::None);
                                cx.notify();
                            })
                            .px(px(9.))
                            .h(px(28.))
                            .child(label("取消", 12., theme_text())),
                        ),
                )
                .child(label(
                    "正式任务会在完成前检查成功条件、必需产物和评审状态。探索任务可以只保留会话结果。",
                    12.,
                    theme_muted(),
                ))
                .child(input_box(
                    self,
                    Field::RoomTitle,
                    "任务名称",
                    34.,
                    cx,
                ))
                .child(input_box(
                    self,
                    Field::RoomObjective,
                    "目标和背景",
                    92.,
                    cx,
                ));
            let mut task_options = row().gap(px(6.));
            for (index, (formal, title)) in [(true, "正式任务"), (false, "探索任务")]
                .into_iter()
                .enumerate()
            {
                let selected = self.room_formal == formal;
                task_options = task_options.child(
                    action(("room-form-kind", index), title, cx, move |app, _, cx| {
                        app.room_formal = formal;
                        cx.notify();
                    })
                    .px(px(10.))
                    .h(px(29.))
                    .rounded(px(8.))
                    .bg(if selected {
                        rgba((theme_accent() << 8) | 0x24)
                    } else {
                        rgba((theme_edge() << 8) | 0x88)
                    })
                    .child(label(
                        title,
                        10.,
                        if selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            task_options = task_options.child(div().flex_1());
            for (index, (risk, title)) in
                [("low", "低风险"), ("normal", "普通"), ("high", "高风险")]
                    .into_iter()
                    .enumerate()
            {
                let selected = self.room_risk == risk;
                task_options = task_options.child(
                    action(("room-form-risk", index), title, cx, move |app, _, cx| {
                        app.room_risk = risk.into();
                        cx.notify();
                    })
                    .px(px(7.))
                    .h(px(27.))
                    .rounded(px(7.))
                    .bg(if selected {
                        rgba((theme_edge() << 8) | 0xff)
                    } else {
                        rgba(0x00000000)
                    })
                    .child(label(
                        title,
                        11.,
                        if selected {
                            theme_text()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            form = form.child(task_options);
            let workspace_options = [
                ("read_only", "只读项目目录"),
                ("shared_write", "授权共享写入"),
                ("worktree", "独立 Worktree"),
            ];
            let mut workspace = row().gap(px(5.));
            for (index, (mode, title)) in workspace_options.into_iter().enumerate() {
                let selected = self.room_workspace_mode == mode;
                workspace = workspace.child(
                    action(
                        ("room-form-workspace", index),
                        title,
                        cx,
                        move |app, _, cx| {
                            app.room_workspace_mode = mode.into();
                            app.room_worktree_enabled = mode == "worktree";
                            cx.notify();
                        },
                    )
                    .flex_1()
                    .justify_center()
                    .h(px(30.))
                    .rounded(px(7.))
                    .bg(if selected {
                        rgba((theme_accent() << 8) | 0x22)
                    } else {
                        rgba((theme_edge() << 8) | 0x88)
                    })
                    .child(label(
                        title,
                        11.,
                        if selected {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    )),
                );
            }
            form = form.child(workspace);
            form = form.child(label(
                if self.room_worktree_enabled {
                    "首次运行时自动创建并绑定独立工作树，后续运行沿用该目录。"
                } else {
                    "使用项目目录，按所选模式控制文件写入。"
                },
                13.,
                theme_muted(),
            ));
            if self.room_formal {
                form = form
                    .child(input_box(
                        self,
                        Field::RoomSuccess,
                        "成功条件，用逗号分隔",
                        34.,
                        cx,
                    ))
                    .child(label("必需产物", 11., theme_text()).font_weight(Weight::MEDIUM));
                for (row_index, items) in ARTIFACTS.chunks(3).enumerate() {
                    let mut choices = row().gap(px(6.));
                    for (column, (id, title)) in items.iter().copied().enumerate() {
                        let bit = 1u16 << (row_index * 3 + column);
                        let selected = self.room_required_artifacts & bit != 0;
                        choices = choices.child(
                            action(
                                ("room-form-artifact", row_index * 3 + column),
                                title,
                                cx,
                                move |app, _, cx| {
                                    app.room_required_artifacts ^= bit;
                                    cx.notify();
                                },
                            )
                            .flex_1()
                            .justify_center()
                            .h(px(28.))
                            .rounded(px(7.))
                            .bg(if selected {
                                rgba((theme_accent() << 8) | 0x22)
                            } else {
                                rgba((theme_edge() << 8) | 0x88)
                            })
                            .child(label(
                                if selected {
                                    format!("✓ {title}")
                                } else {
                                    title.into()
                                },
                                11.,
                                if selected {
                                    theme_accent()
                                } else {
                                    theme_muted()
                                },
                            )),
                        );
                        let _ = id;
                    }
                    form = form.child(choices);
                }
                form = form.child(
                    action(
                        "room-form-auto-complete",
                        "允许符合策略的低风险自动完成",
                        cx,
                        |app, _, cx| {
                            app.room_auto_complete_allowed = !app.room_auto_complete_allowed;
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .gap(px(8.))
                    .h(px(30.))
                    .child(label(
                        if self.room_auto_complete_allowed {
                            "☑"
                        } else {
                            "□"
                        },
                        13.,
                        if self.room_auto_complete_allowed {
                            theme_accent()
                        } else {
                            theme_muted()
                        },
                    ))
                    .child(label(
                        "允许符合策略的低风险自动完成",
                        11.,
                        theme_text(),
                    )),
                );
            }
            let can_create = !self.room_title.trim().is_empty()
                && !self.room_objective.trim().is_empty()
                && (!self.room_formal
                    || (!self.room_success.trim().is_empty() && self.room_required_artifacts != 0));
            let create_button = if can_create {
                action("room-form-create", "创建任务", cx, |app, _, cx| {
                    app.act(Action::RoomCreate, cx)
                })
                .px(px(12.))
                .h(px(34.))
                .rounded(px(8.))
                .bg(rgb(theme_accent()))
                .child(label("创建任务", 12., theme_base()))
                .into_any_element()
            } else {
                row()
                    .id("room-form-create-disabled")
                    .role(Role::Button)
                    .aria_label("创建任务")
                    .justify_center()
                    .px(px(12.))
                    .h(px(34.))
                    .rounded(px(8.))
                    .bg(rgb(theme_accent()))
                    .opacity(0.4)
                    .child(label("创建任务", 12., theme_base()))
                    .into_any_element()
            };
            form = form.child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        action("room-form-cancel", "取消", cx, |app, _, cx| {
                            app.room_form = false;
                            app.focus(Field::None);
                            cx.notify();
                        })
                        .px(px(9.))
                        .h(px(32.))
                        .child(label("取消", 12., theme_text())),
                    )
                    .child(create_button),
            );
            let close = cx.listener(|app, _, _, cx| {
                app.room_form = false;
                app.focus(Field::None);
                cx.notify();
            });
            shade = shade.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000072))
                    .on_mouse_down(MouseButton::Left, close)
                    .child(form),
            );
        }
        if panel == Panel::Room && self.room_invite_form {
            let editing = self.room_agent_edit_id.is_some();
            let template_editing = self.room_template_editing;
            let templates = self
                .collaboration_snapshot
                .as_ref()
                .map(|snapshot| snapshot.templates.clone())
                .unwrap_or_default();
            let mut form = col()
                .id("room-agent-template-form")
                .w(px(650.))
                .h(px((h - 90.).clamp(420., 760.)))
                .overflow_y_scroll()
                .gap(px(12.))
                .p(px(22.))
                .rounded(px(16.))
                .bg(rgb(theme_panel()))
                .border_1()
                .border_color(rgb(theme_edge()))
                .shadow_lg()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .child(
                            label(
                                if template_editing {
                                    if self.room_agent_template_id.is_some() {
                                        "编辑 Agent 模板"
                                    } else {
                                        "新建 Agent 模板"
                                    }
                                } else if editing {
                                    "编辑当前频道角色"
                                } else {
                                    "邀请 Agent"
                                },
                                17.,
                                theme_text(),
                            )
                            .font_weight(Weight::SEMIBOLD),
                        )
                        .child(div().flex_1())
                        .child(chip("取消", cx, |app, _, cx| {
                            app.room_invite_form = false;
                            app.room_template_editing = false;
                            app.room_model_picker_open = false;
                            app.room_agent_template_id = None;
                            app.focus(Field::None);
                            cx.notify();
                        })),
                );
            if !editing {
                let mut template_row = row().gap(px(5.)).flex_wrap();
                for (index, template) in templates.iter().enumerate() {
                    let name = template["name"].as_str().unwrap_or("Agent");
                    let selected =
                        self.room_agent_template_id.as_deref() == template["id"].as_str();
                    template_row = template_row.child(
                        action(
                            ("room-agent-template", index),
                            format!("使用角色模板 {name}"),
                            cx,
                            move |app, _, cx| app.act(Action::RoomInviteTemplate(index), cx),
                        )
                        .h(px(25.))
                        .px(px(8.))
                        .rounded(px(7.))
                        .bg(if selected {
                            rgba((theme_accent() << 8) | 0x29)
                        } else {
                            rgb(theme_raised())
                        })
                        .border_1()
                        .border_color(if selected {
                            theme_tint(theme_accent(), 90)
                        } else {
                            rgb(theme_edge())
                        })
                        .child(label(
                            name,
                            ROOM_META_SIZE,
                            if selected {
                                theme_accent()
                            } else {
                                theme_text()
                            },
                        )),
                    );
                }
                if !templates.is_empty() {
                    form = form
                        .child(label("角色模板", ROOM_META_SIZE, theme_muted()))
                        .child(template_row);
                }
                let mut template_actions = row().gap(px(7.)).flex_wrap();
                template_actions = template_actions.child(
                    action(
                        "room-agent-template-new",
                        "新建 Agent 模板",
                        cx,
                        |app, _, cx| {
                            app.room_agent_role.clear();
                            app.room_agent_name.clear();
                            app.room_agent_capability.clear();
                            app.room_agent_model.clear();
                            app.room_model_picker_open = false;
                            app.room_agent_template_id = None;
                            app.room_agent_edit_id = None;
                            app.room_agent_has_profile = false;
                            app.room_template_editing = true;
                            app.focus(Field::RoomAgentRole);
                            cx.notify();
                        },
                    )
                    .h(px(27.))
                    .px(px(9.))
                    .rounded(px(7.))
                    .bg(rgb(theme_raised()))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .child(label(
                        "＋ 新建模板",
                        ROOM_META_SIZE,
                        theme_accent(),
                    )),
                );
                if let Some(index) = templates.iter().position(|template| {
                    self.room_agent_template_id.as_deref() == template["id"].as_str()
                }) {
                    template_actions = template_actions.child(
                        action(
                            "room-agent-template-edit",
                            "编辑所选 Agent 模板",
                            cx,
                            move |app, _, cx| {
                                app.room_choose_agent_template(index, cx);
                                app.room_template_editing = true;
                                app.room_invite_form = true;
                                app.focus(Field::RoomAgentRole);
                                cx.notify();
                            },
                        )
                        .h(px(27.))
                        .px(px(9.))
                        .rounded(px(7.))
                        .bg(rgb(theme_raised()))
                        .border_1()
                        .border_color(rgb(theme_edge()))
                        .child(label(
                            "编辑所选模板",
                            ROOM_META_SIZE,
                            theme_text(),
                        )),
                    );
                }
                form = form.child(template_actions);
            }
            form = form
                .child(input_box(self, Field::RoomAgentRole, "角色名称", 34., cx))
                .child(input_box(self, Field::RoomAgentName, "Agent 名称", 34., cx))
                .child(input_box(
                    self,
                    Field::RoomAgentCapability,
                    "能力说明 · 多行角色提示词",
                    184.,
                    cx,
                ))
                .child(
                    div()
                        .w_full()
                        .text_size(px(ROOM_META_SIZE))
                        .line_height(px(16.))
                        .text_color(rgb(theme_muted()))
                        .whitespace_normal()
                        .child("这段内容会作为 Agent 角色提示词提供给模型。建议写清角色目标、负责与不负责的范围、执行步骤、检查与验证方式、失败时的处理、交付物格式和禁止事项。可粘贴较长内容，按 Shift+Return 换行。"),
                );
            let current_model = self
                .project()
                .and_then(Project::chat)
                .and_then(|chat| chat.model.clone());
            form =
                form.child(label("模型", ROOM_META_SIZE, theme_text()).font_weight(Weight::MEDIUM));
            let mut model_choices = row().gap(px(6.)).flex_wrap();
            model_choices = model_choices.child(
                action(
                    "room-agent-model-default",
                    "跟随默认模型",
                    cx,
                    |app, _, cx| {
                        app.room_agent_model.clear();
                        app.focus(Field::RoomAgentModel);
                        cx.notify();
                    },
                )
                .h(px(26.))
                .px(px(9.))
                .rounded_full()
                .bg(if self.room_agent_model.is_empty() {
                    rgba((theme_accent() << 8) | 0x29)
                } else {
                    rgb(theme_raised())
                })
                .border_1()
                .border_color(rgb(theme_edge()))
                .child(label("跟随默认模型", ROOM_META_SIZE, theme_text())),
            );
            if let Some(current_model) = current_model {
                let model_id = current_model.clone();
                model_choices = model_choices.child(
                    action(
                        "room-agent-model-current",
                        format!("选择当前模型 {current_model}"),
                        cx,
                        move |app, _, cx| {
                            app.room_agent_model = model_id.clone();
                            app.focus(Field::RoomAgentModel);
                            cx.notify();
                        },
                    )
                    .h(px(26.))
                    .px(px(9.))
                    .rounded_full()
                    .bg(if self.room_agent_model == current_model {
                        rgba((theme_accent() << 8) | 0x29)
                    } else {
                        rgb(theme_raised())
                    })
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .child(label(
                        format!("当前 · {current_model}"),
                        ROOM_META_SIZE,
                        theme_accent(),
                    )),
                );
            }
            form = form
                .child(model_choices)
                .child(input_box(
                    self,
                    Field::RoomAgentModel,
                    "输入 app-server 支持的模型 ID，留空则跟随默认模型",
                    34.,
                    cx,
                ))
                .child(
                    action(
                        "room-agent-model-list-toggle",
                        "浏览 app-server 可用模型",
                        cx,
                        |app, _, cx| {
                            app.room_model_picker_open = !app.room_model_picker_open;
                            if app.room_model_picker_open {
                                app.room_load_models(cx);
                            }
                            cx.notify();
                        },
                    )
                    .justify_start()
                    .h(px(27.))
                    .px(px(8.))
                    .rounded(px(7.))
                    .bg(rgb(theme_raised()))
                    .border_1()
                    .border_color(rgb(theme_edge()))
                    .child(label(
                        if self.room_model_picker_open {
                            "收起可用模型"
                        } else {
                            "浏览 app-server 可用模型"
                        },
                        ROOM_META_SIZE,
                        theme_accent(),
                    )),
                )
                .child(label(
                    if template_editing {
                        "保存后模板可在邀请 Agent 时直接复用。"
                    } else if editing {
                        "角色修改仅在当前任务频道生效。"
                    } else {
                        "邀请后会加入当前项目协作工作区，并保留角色能力说明和模型设置。"
                    },
                    ROOM_META_SIZE,
                    theme_muted(),
                ));
            if self.room_model_loading {
                form = form.child(label(
                    "正在读取 app-server 可用模型…",
                    ROOM_META_SIZE,
                    theme_muted(),
                ));
            }
            if let Some(error) = self.room_model_error.as_ref() {
                form = form.child(label(error.clone(), ROOM_META_SIZE, AMBER));
            }
            if self.room_model_picker_open && !self.room_model_options.is_empty() {
                let mut options = col()
                    .id("room-agent-model-options")
                    .w_full()
                    .max_h(px(190.))
                    .overflow_y_scroll()
                    .gap(px(3.))
                    .p(px(5.))
                    .rounded(px(9.))
                    .bg(rgb(theme_base()))
                    .border_1()
                    .border_color(rgb(theme_edge()));
                for (index, option) in self.room_model_options.iter().enumerate() {
                    let model_id = option["model"]
                        .as_str()
                        .or(option["id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    let name = option["displayName"]
                        .as_str()
                        .filter(|name| !name.is_empty())
                        .unwrap_or(&model_id)
                        .to_owned();
                    let description = option["description"].as_str().unwrap_or_default();
                    let selected = self.room_agent_model == model_id;
                    let selected_id = model_id.clone();
                    options = options.child(
                        action(
                            ("room-agent-model-option", index),
                            format!("选择模型 {name}"),
                            cx,
                            move |app, _, cx| {
                                app.room_agent_model = selected_id.clone();
                                app.room_model_picker_open = false;
                                app.room_model_error = None;
                                app.focus(Field::RoomAgentModel);
                                cx.notify();
                            },
                        )
                        .justify_start()
                        .w_full()
                        .h(px(34.))
                        .gap(px(9.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .when(selected, |d| d.bg(rgba((theme_accent() << 8) | 0x25)))
                        .child(label(name, ROOM_META_SIZE, theme_text()))
                        .child(div().flex_1())
                        .child(label(model_id, ROOM_META_SIZE, theme_muted()).font_family(MONO))
                        .when(!description.is_empty(), |d| {
                            d.child(label(description.to_owned(), ROOM_TINY_SIZE, theme_muted()))
                        }),
                    );
                }
                form = form.child(options);
            }
            let mut actions =
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(chip("取消", cx, |app, _, cx| {
                        app.room_invite_form = false;
                        app.room_agent_edit_id = None;
                        app.room_agent_has_profile = false;
                        app.room_agent_template_id = None;
                        app.room_template_editing = false;
                        app.room_agent_model.clear();
                        app.room_model_picker_open = false;
                        app.focus(Field::None);
                        cx.notify();
                    }));
            if editing && self.room_agent_has_profile {
                actions = actions.child(chip("恢复全局角色", cx, |app, _, cx| {
                    app.act(Action::RoomProfileReset, cx)
                }));
            } else if !editing && !template_editing {
                actions = actions.child(chip("保存为新模板", cx, |app, _, cx| {
                    app.act(Action::RoomSaveAgentTemplate, cx)
                }));
            }
            actions = actions.child(
                action(
                    "room-agent-submit",
                    if template_editing {
                        "保存 Agent 模板"
                    } else if editing {
                        "保存角色"
                    } else {
                        "邀请 Agent"
                    },
                    cx,
                    move |app, _, cx| {
                        app.act(
                            if template_editing {
                                Action::RoomSaveAgentTemplate
                            } else if editing {
                                Action::RoomProfileSubmit
                            } else {
                                Action::RoomInviteSubmit
                            },
                            cx,
                        )
                    },
                )
                .px(px(12.))
                .h(px(30.))
                .rounded(px(8.))
                .bg(rgb(theme_accent()))
                .child(label(
                    if template_editing {
                        "保存模板"
                    } else if editing {
                        "保存角色"
                    } else {
                        "邀请 Agent"
                    },
                    ROOM_META_SIZE,
                    0xffffff,
                )),
            );
            form = form.child(actions);
            let close = cx.listener(|app, _, _, cx| {
                app.room_invite_form = false;
                app.focus(Field::None);
                cx.notify();
            });
            shade = shade.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgba(0x00000072))
                    .on_mouse_down(MouseButton::Left, close)
                    .child(form),
            );
        }
        shade
    }
}
#[test]
fn dial_fits_in_window() {
    // The footer is below the face. A keyboard launch centres the dial itself.
    assert_eq!(wheel_position(1340., 824., None), (515., 257.));
    assert_eq!(wheel_position(800., 510., Some((350., 272.))), (195., 117.));
    assert_eq!(wheel_position(300., 340., None), (-5., -2.));
    assert_eq!(wheel_position(800., 510., Some((0., 0.))), (10., 10.));
    assert_eq!(wheel_position(800., 510., Some((800., 510.))), (480., 156.));
    assert_eq!(visible_tools(0), [2]);
    assert_eq!(visible_tools(255), WHEEL);
}

use super::*;
use crate::app::new_project::Start;

impl NullwaveApp {
    pub(super) fn project_launcher(
        &mut self,
        shade: Div,
        width: f32,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let ink = theme_accent();
        let selected = self.new_project.selection(self.visible, &self.tools);
        let ready = self.loaded && self.new_project.location.is_some() && !self.new_project.busy;
        let location = self
            .new_project
            .location
            .as_deref()
            .map(launch::display)
            .unwrap_or_else(|| "…".into());
        let submit = selected.map_or_else(
            || "创建项目".into(),
            |s| format!("创建并用 {} 开始", s.title()),
        );
        let mut tools = row().gap(px(6.)).mt(px(10.)).h(px(50.));
        for (i, option) in Start::options(self.visible).enumerate() {
            let installed = self.loaded && self.tools[option.index()].is_some();
            let active = selected == Some(option);
            let title = if !self.loaded {
                "正在检测".into()
            } else if !installed {
                format!("{} 未安装", option.title())
            } else {
                option.title().to_owned()
            };
            tools = tools.child(
                action(("project-start", i), title, cx, move |app, _, _| {
                    if app.tools[option.index()].is_some() && !app.new_project.busy {
                        app.new_project.selected = Some(option);
                        app.focus(Field::ProjectName);
                    }
                })
                .aria_selected(active)
                .on_hover(cx.listener(move |app, over: &bool, _, cx| {
                    if *over {
                        app.new_project.hovered = Some(option);
                    } else if app.new_project.hovered == Some(option) {
                        app.new_project.hovered = None;
                    }
                    cx.notify();
                }))
                .flex_1()
                .h_full()
                .rounded(px(9.))
                .border_1()
                .bg(if active {
                    rgba((ink << 8) | 36)
                } else {
                    preferences::surface_ink(0xffffff, 0.03)
                })
                .border_color(if active {
                    rgba((ink << 8) | 171)
                } else {
                    rgba(0xffffff21)
                })
                .when(!installed, |d| d.opacity(0.44).cursor_default())
                .child(self.art.element(
                    Art::Tool(option.index(), option.tint()),
                    19.,
                    19.,
                    window,
                )),
            );
        }
        let title = row()
            .h(px(22.))
            .child(label("新建项目", 14., theme_text()).font_weight(Weight::SEMIBOLD))
            .child(div().flex_1())
            .child(
                action(
                    "open-existing",
                    "打开已有文件夹…",
                    cx,
                    |app, _, cx| app.pick_project_folder(true, cx),
                )
                .gap(px(8.))
                .h_full()
                .when(!ready, |d| d.opacity(0.5).cursor_default())
                .child(self.symbol("folder", 11, ink, 14., window))
                .child(label("打开已有文件夹…", 11., ink).font_weight(Weight::MEDIUM)),
            );
        let input = row()
            .mt(px(13.))
            .h(px(40.))
            .px(px(11.))
            .gap(px(12.))
            .rounded(px(9.))
            .border_1()
            .bg(preferences::surface_ink(0xffffff, 0.035))
            .border_color(rgba(
                (ink << 8)
                    | if self.field == Field::ProjectName {
                        145
                    } else {
                        71
                    },
            ))
            .child(self.symbol("folder", 12, ink, 15., window))
            .child(self.input(Field::ProjectName, "输入项目名称，如 my-app", cx));
        let path = row()
            .mt(px(6.))
            .gap(px(6.))
            .h(px(20.))
            .child(label("位置", 11., theme_muted()))
            .child(
                action(
                    "pick-location",
                    format!("选择项目位置 {location}"),
                    cx,
                    |app, _, cx| app.pick_project_folder(false, cx),
                )
                .gap(px(4.))
                .px(px(6.))
                .max_w(px(205.))
                .h_full()
                .bg(rgba(0xffffff0d))
                .rounded(px(4.))
                .child(label(location, 10., theme_muted()).font_family(MONO))
                .child(self.symbol("chevron.down", 7, theme_muted(), 9., window)),
            );
        let mut legend = row()
            .mt(px(14.))
            .h(px(13.))
            .child(label("启动工具", 11., theme_muted()).font_weight(Weight::MEDIUM))
            .child(div().flex_1());
        if let Some(option) = self.new_project.hovered {
            let hint = if !self.loaded {
                "正在检测".to_owned()
            } else if self.tools[option.index()].is_none() {
                format!("{} 未安装", option.title())
            } else {
                option.title().to_owned()
            };
            legend = legend.child(label(hint, 11., theme_muted()));
        }
        let submit = action("create-project", submit.clone(), cx, |app, _, cx| {
            app.submit_new_project(cx)
        })
        .gap(px(7.))
        .mt(px(12.))
        .h(px(36.))
        .rounded(px(8.))
        .bg(rgb(ink))
        .when(!ready, |d| d.opacity(0.5).cursor_default())
        .child(label(submit, 13., theme_panel()).font_weight(Weight::SEMIBOLD))
        .child(
            row()
                .w(px(16.))
                .h(px(18.))
                .justify_center()
                .rounded(px(4.))
                .bg(rgba(0x00000024))
                .child(label("↵", 10., theme_panel()).font_weight(Weight::SEMIBOLD)),
        );
        let panel = col()
            .occlude()
            .w(px(536f32.min(width - 40.)))
            .p(px(15.))
            .rounded(px(13.))
            .bg(rgb(theme_panel()))
            .border_1()
            .border_color(rgba(0xffffff26))
            .shadow(vec![
                gpui::BoxShadow::new(px(0.), px(-5.), rgba(0x0000003d).into()).blur_radius(px(12.)),
            ])
            .child(title)
            .child(input)
            .child(path)
            .child(legend)
            .child(tools)
            .when_some(self.new_project.message.clone(), |d, msg| {
                d.child(label(msg, 11., AMBER).mt(px(6.)))
            })
            .child(submit);
        shade.flex().justify_center().items_center().child(panel)
    }
}

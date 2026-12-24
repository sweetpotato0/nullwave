use super::*;

fn bar(width: f32, height: f32, ink: u32, alpha: u8) -> Div {
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded_full()
        .bg(rgba((ink << 8) | u32::from(alpha)))
}

pub(super) fn preview(theme: ThemePalette) -> Stateful<Div> {
    row()
        .relative()
        .flex_none()
        .h(px(118.))
        .w_full()
        .id("theme-preview")
        .aria_label(format!("{} 主题界面预览", theme.name))
        .child(
            col()
                .w(px(105.))
                .h(px(82.))
                .flex_none()
                .p(px(12.))
                .gap(px(7.))
                .bg(rgb(theme.side))
                .child(bar(39., 4., theme.accent, 255))
                .child(bar(52., 3., theme.muted, 153))
                .child(bar(44., 3., theme.muted, 82))
                .child(div().flex_1())
                .child(bar(7., 7., theme.accent, 230)),
        )
        .child(
            col()
                .flex_1()
                .h_full()
                .p(px(12.))
                .gap(px(9.))
                .rounded_r(px(14.))
                .bg(rgb(theme.base))
                .child(
                    row()
                        .child(
                            label("SESSION / 04", 8., theme.muted)
                                .font_family(MONO)
                                .font_weight(Weight::MEDIUM),
                        )
                        .child(div().flex_1())
                        .child(bar(6., 6., theme.accent, 255)),
                )
                .child(bar(116., 7., theme.text, 219))
                .child(bar(172., 4., theme.muted, 89))
                .child(div().flex_1())
                .child(
                    row()
                        .gap(px(6.))
                        .child(label("正在执行", 8., theme.accent).font_weight(Weight::MEDIUM))
                        .child(bar(33., 4., theme.accent, 51)),
                ),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(px(14.))
                .border_1()
                .border_color(rgba((theme.edge << 8) | 179)),
        )
}

impl NullwaveApp {
    pub(super) fn theme_grid(
        &mut self,
        options: &[usize],
        window: &mut Window,
        cx: &Context<Self>,
    ) -> Div {
        let reduce_motion = NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        let mut grid = col().w_full().flex_none().gap(px(10.));
        for chunk in options.chunks(3) {
            let mut line = row().w_full().gap(px(10.)).h(px(84.)).flex_none();
            for &index in chunk {
                let theme = THEMES[index];
                let selected = index
                    == if self.appearance.follow {
                        theme_index()
                    } else {
                        self.appearance.preferred
                    };
                let hover = self.appearance.preview == Some(index);
                let border = if selected || hover {
                    rgba((theme_accent() << 8) | if selected { 204 } else { 128 })
                } else {
                    rgba((theme_edge() << 8) | 184)
                };
                let swatch = row()
                    .relative()
                    .w_full()
                    .h(px(44.))
                    .flex_none()
                    .rounded(px(10.))
                    .bg(rgb(theme.base))
                    .child(
                        col()
                            .flex_none()
                            .w(px(43.))
                            .h_full()
                            .p(px(8.))
                            .gap(px(5.))
                            .rounded_l(px(10.))
                            .bg(rgb(theme.side))
                            .child(bar(20., 3., theme.accent, 255))
                            .child(bar(27., 3., theme.muted, 140))
                            .child(bar(23., 3., theme.muted, 71)),
                    )
                    .child(
                        col()
                            .flex_1()
                            .gap(px(7.))
                            .px(px(8.))
                            .child(bar(44., 4., theme.text, 194))
                            .child(bar(62., 3., theme.muted, 89))
                            .child(
                                row().gap(px(4.)).children(
                                    theme.swatches[1..4]
                                        .iter()
                                        .map(|&color| bar(4., 4., color, 255)),
                                ),
                            ),
                    )
                    .when(selected, |d| {
                        d.child(at(6., 6.).child(self.symbol(
                            "checkmark.circle.fill",
                            14,
                            theme.accent,
                            19.,
                            window,
                        )))
                    });
                let option = action(
                    ("settings-theme-option", index),
                    format!("选择{}主题", theme.name),
                    cx,
                    move |app, _, cx| {
                        app.appearance.select(index);
                        store::set_string("oneTheme", theme.name);
                        store::set_flag("oneFollowSystemAppearance", false);
                        cx.notify();
                    },
                )
                .aria_selected(selected)
                .on_hover(cx.listener(move |app, inside: &bool, _, cx| {
                    if app.settings_section == SettingsSection::Appearance {
                        app.appearance.hover(index, *inside);
                        cx.notify();
                    }
                }))
                .absolute()
                .inset_0()
                .flex_col()
                .items_start()
                .gap(px(8.))
                .p(px(9.))
                .rounded(px(15.))
                .bg(preferences::surface_ink(theme.base, 0.62))
                .when(hover && !reduce_motion, |d| {
                    d.left(px(-1.75))
                        .right(px(-1.75))
                        .top(px(-0.5))
                        .bottom(px(-0.5))
                })
                .when(selected, |d| {
                    d.shadow(vec![
                        gpui::BoxShadow::new(
                            px(0.),
                            px(4.),
                            rgba((theme_accent() << 8) | 31).into(),
                        )
                        .blur_radius(px(24.)),
                    ])
                })
                .child(swatch)
                .child(label(theme.name, 11., theme.text).font_weight(if selected {
                    Weight::SEMIBOLD
                } else {
                    Weight::MEDIUM
                }))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(15.))
                        .border(px(if selected { 1.5 } else { 1. }))
                        .border_color(border),
                );
                // Keep the three columns the same width even on a partially filled row.
                line = line.child(div().relative().flex_1().h_full().child(option));
            }
            grid = grid.child(line.children((chunk.len()..3).map(|_| div().flex_1())));
        }
        grid
    }
}

use super::*;
use crate::app::{chat::Attachment, gallery::Gallery};

pub(super) fn tile(
    images: Arc<[Attachment]>,
    index: usize,
    key: String,
    draft: bool,
    compact: bool,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let item = &images[index];
    let preview = item.preview.clone();
    let (width, height) = item.dimensions;
    let ratio = width as f32 / height as f32;
    let strip = compact || images.len() > 1;
    let (w, h) = if draft {
        (62., 62.)
    } else if strip {
        (82. * ratio.clamp(0.55, 3.), 82.)
    } else {
        let scale = (240. / width.max(height) as f32).min(1.);
        (scale * width as f32, scale * height as f32)
    };
    let group = images.clone();
    action(
        key,
        format!("预览图片 {}，{}", index + 1, item.name),
        cx,
        move |app, _, cx| app.show_gallery(group.clone(), index, cx),
    )
    .w(px(w.max(1.)))
    .h(px(h.max(1.)))
    .flex_none()
    .overflow_hidden()
    .rounded(px(if strip { 9. } else { 7. }))
    .when(strip && !draft, |d| {
        d.border_1()
            .border_color(preferences::surface_ink(theme_text(), 0.18))
    })
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |app, _, window, cx| {
            app.image_options(images.clone(), index, window, cx);
            cx.stop_propagation();
        }),
    )
    .child(
        gpui::img(preview)
            .size_full()
            .object_fit(if strip && !draft {
                gpui::ObjectFit::Cover
            } else {
                gpui::ObjectFit::Contain
            }),
    )
}

pub(super) fn strip(
    images: &[Attachment],
    message: usize,
    cx: &Context<NullwaveApp>,
) -> Stateful<Div> {
    let group: Arc<[Attachment]> = images.into();
    row()
        .id(("message-images", message))
        .w_full()
        .flex_none()
        .overflow_x_scroll()
        .gap(px(5.))
        .children((0..images.len()).map(|i| {
            tile(
                group.clone(),
                i,
                format!("message-image-{message}-{i}"),
                false,
                false,
                cx,
            )
        }))
}

/// Only materialize thumbnails for visible list rows. The gallery contains
/// the loaded originals in display order, even if a neighbour failed to load.
pub(super) fn referenced(
    app: &NullwaveApp,
    urls: &[Arc<str>],
    key: String,
    compact: bool,
    file: bool,
    inspector: bool,
    cx: &Context<NullwaveApp>,
) -> Div {
    use crate::app::inline_images::Status;
    let mut ready = Vec::new();
    let mut remaining = Vec::new();
    for (i, url) in urls.iter().enumerate() {
        let state = app.thumbnail(url.clone(), file, inspector, false, cx);
        match state {
            Status::Ready(image) => ready.push(image),
            _ => remaining.push((i, state, url.clone())),
        }
    }
    let group: Arc<[Attachment]> = ready.into();
    let mut strip = row()
        .id(key.clone())
        .w_full()
        .flex_none()
        .gap(px(5.))
        .overflow_x_scroll();
    let mut next = 0;
    let mut pending = remaining.into_iter().peekable();
    for i in 0..urls.len() {
        let id = format!("{key}-{i}");
        if pending.peek().is_some_and(|v| v.0 == i) {
            let (_, state, url) = pending.next().unwrap();
            let placeholder = match state {
                Status::Loading => label("正在载入图片…", 11., theme_muted()).into_any_element(),
                Status::Failed(_) | Status::Remote => {
                    let title = match state {
                        Status::Failed(reason) => format!("{reason} · 重试"),
                        _ => "加载网络图片".to_owned(),
                    };
                    action(id, title.clone(), cx, move |app, _, cx| {
                        app.thumbnail(url.clone(), file, inspector, true, cx);
                        cx.notify();
                    })
                    .px(px(8.))
                    .py(px(6.))
                    .child(label(title, 11., theme_muted()))
                    .into_any_element()
                }
                Status::Ready(_) => unreachable!(),
            };
            strip = strip.child(
                row()
                    .flex_none()
                    .h(px(if compact { 82. } else { 46. }))
                    .child(placeholder),
            );
        } else {
            strip = strip.child(tile(
                group.clone(),
                next,
                id,
                false,
                compact || urls.len() > 1,
                cx,
            ));
            next += 1;
        }
    }
    div().w_full().flex_none().child(strip)
}

pub(super) fn popover(g: &Gallery, w: f32, h: f32, cx: &Context<NullwaveApp>) -> Div {
    let width = (w - 24.).clamp(1., 640.);
    let height = (h - 24.).clamp(1., 460.);
    let item = &g.images[g.selected];
    let mut footer = row()
        .flex_none()
        .px(px(11.))
        .gap(px(10.))
        .h(px(34.))
        .border_t_1()
        .border_color(rgb(theme_edge()))
        .child(
            label(item.name.clone(), 10., theme_muted())
                .font_family(MONO)
                .flex_1(),
        );
    if g.images.len() > 1 {
        for (step, name, icon, enabled) in [
            (-1, "上一张", "‹", g.selected != 0),
            (1, "下一张", "›", g.selected + 1 < g.images.len()),
        ] {
            if step == 1 {
                footer = footer.child(
                    label(
                        format!("{} / {}", g.selected + 1, g.images.len()),
                        10.,
                        theme_muted(),
                    )
                    .font_family(MONO),
                );
            }
            footer = footer.child(
                action(name, name, cx, move |app, _, cx| app.step_gallery(step, cx))
                    .size(px(22.))
                    .when(!enabled, |d| d.opacity(0.35))
                    .child(label(icon, 19., theme_text())),
            );
        }
    }
    let images = g.images.clone();
    let i = g.selected;
    let frame = row()
        .flex_1()
        .justify_center()
        .min_h_0()
        .p(px(12.))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |app, _, window, cx| {
                app.image_options(images.clone(), i, window, cx);
                cx.stop_propagation();
            }),
        );
    let frame = match &g.artwork {
        Some(Ok(data)) => frame.child(
            gpui::img(data.clone())
                .size_full()
                .object_fit(gpui::ObjectFit::Contain),
        ),
        Some(Err(error)) => frame.child(
            action("retry-gallery", "重新加载原图", cx, |app, _, cx| {
                app.step_gallery(0, cx)
            })
            .p(px(8.))
            .child(label(format!("{error} · 重试"), 13., theme_muted())),
        ),
        None => frame.child(label("正在载入图片…", 12., theme_muted())),
    };
    div()
        .absolute()
        .inset_0()
        .occlude()
        .child(div().absolute().inset_0().on_mouse_down(
            MouseButton::Left,
            cx.listener(|app, _, _, cx| {
                app.gallery = None;
                cx.stop_propagation();
                cx.notify();
            }),
        ))
        .child(
            col()
                .absolute()
                .occlude()
                .left(px((w - width) / 2.))
                .top(px((h - height) / 2.))
                .w(px(width))
                .h(px(height))
                .overflow_hidden()
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(theme_edge()))
                .bg(rgb(theme_panel()))
                .shadow_lg()
                .child(frame)
                .child(footer),
        )
}

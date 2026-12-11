use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

pub const THEMES: &[&str] = &[
    "Phosphor",
    "Catppuccin Mocha",
    "Tokyo Night Night",
    "Dracula",
    "Nord",
    "Gruvbox Dark",
    "Rosé Pine",
    "Kanagawa Wave",
    "One Dark",
    "Solarized Dark",
    "Material Ocean",
    "Ayu Mirage",
];
pub const SCENES: &[&str] = &[
    "纯净深色",
    "极光脉冲",
    "电路网格",
    "量子粒子",
    "星轨回廊",
    "潮汐流线",
    "轨道环",
];
pub const FONTS: &[&str] = &[
    "Menlo",
    "SF Mono",
    "Monaco",
    "JetBrains Mono",
    "IBM Plex Mono",
    "Fira Code",
    "Courier New",
];
pub const FONT_SIZE_RANGE: (f32, f32) = (10.0, 26.0);
pub const LINE_HEIGHT_RANGE: (f32, f32) = (1.0, 2.0);
pub const FONT_WEIGHT_RANGE: (f32, f32) = (0.0, 1.0);
pub const TRACKING_RANGE: (f32, f32) = (-0.5, 2.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThemePalette {
    pub name: &'static str,
    pub background: u32,
    pub sidebar: u32,
    pub swatches: [u32; 5],
    pub file_text: u32,
    pub file_muted: u32,
}

const THEME_PALETTES: &[ThemePalette] = &[
    ThemePalette {
        name: "Phosphor",
        background: 0x0b100e,
        sidebar: 0x101612,
        swatches: [0xb1a5ec, 0x82cdb9, 0xb5ff69, 0xeac484, 0xf39c74],
        file_text: 0xe4eae0,
        file_muted: 0x869b8a,
    },
    ThemePalette {
        name: "Catppuccin Mocha",
        background: 0x1e1e2e,
        sidebar: 0x1b1b29,
        swatches: [0xcba6f7, 0x89b4fa, 0xa6e3a1, 0xf9e2af, 0xf38ba8],
        file_text: 0xcdd6f4,
        file_muted: 0x9399b2,
    },
    ThemePalette {
        name: "Tokyo Night Night",
        background: 0x1a1b26,
        sidebar: 0x16161e,
        swatches: [0xbb9af7, 0x7aa2f7, 0x9ece6a, 0xe0af68, 0xf7768e],
        file_text: 0xc0caf5,
        file_muted: 0x8590b5,
    },
    ThemePalette {
        name: "Dracula",
        background: 0x282a36,
        sidebar: 0x21222c,
        swatches: [0xbd93f9, 0x8be9fd, 0x50fa7b, 0xf1fa8c, 0xff79c6],
        file_text: 0xf8f8f2,
        file_muted: 0x8996bd,
    },
    ThemePalette {
        name: "Nord",
        background: 0x2e3440,
        sidebar: 0x292e39,
        swatches: [0xb48ead, 0x81a1c1, 0xa3be8c, 0xebcb8b, 0xbf616a],
        file_text: 0xd8dee9,
        file_muted: 0x8996ac,
    },
    ThemePalette {
        name: "Gruvbox Dark",
        background: 0x282828,
        sidebar: 0x232323,
        swatches: [0xd3869b, 0x83a598, 0xb8bb26, 0xfabd2f, 0xfb4934],
        file_text: 0xebdbb2,
        file_muted: 0xa89984,
    },
    ThemePalette {
        name: "Rosé Pine",
        background: 0x191724,
        sidebar: 0x16141f,
        swatches: [0xc4a7e7, 0x9ccfd8, 0x31748f, 0xf6c177, 0xeb6f92],
        file_text: 0xe0def4,
        file_muted: 0x908caa,
    },
    ThemePalette {
        name: "Kanagawa Wave",
        background: 0x1f1f28,
        sidebar: 0x191922,
        swatches: [0x957fb8, 0x7e9cd8, 0x98bb6c, 0xe6c384, 0xe46876],
        file_text: 0xdcd7ba,
        file_muted: 0x939383,
    },
    ThemePalette {
        name: "One Dark",
        background: 0x282c34,
        sidebar: 0x21252b,
        swatches: [0xc678dd, 0x61afef, 0x98c379, 0xe5c07b, 0xe06c75],
        file_text: 0xabb2bf,
        file_muted: 0x7f848e,
    },
    ThemePalette {
        name: "Solarized Dark",
        background: 0x002b36,
        sidebar: 0x073642,
        swatches: [0xd33682, 0x268bd2, 0x859900, 0xb58900, 0xdc322f],
        file_text: 0x839496,
        file_muted: 0x657b83,
    },
    ThemePalette {
        name: "Material Ocean",
        background: 0x0f111a,
        sidebar: 0x171b2a,
        swatches: [0xc792ea, 0x82aaff, 0xc3e88d, 0xffcb6b, 0xff5370],
        file_text: 0xa6accd,
        file_muted: 0x767c9e,
    },
    ThemePalette {
        name: "Ayu Mirage",
        background: 0x1f2430,
        sidebar: 0x171b24,
        swatches: [0xd4bfff, 0x5ccfe6, 0xbae67e, 0xffcc66, 0xf28779],
        file_text: 0xcbccc6,
        file_muted: 0x707a8c,
    },
];

pub fn theme_palette(name: &str) -> &'static ThemePalette {
    THEME_PALETTES
        .iter()
        .find(|palette| palette.name == name)
        .unwrap_or(&THEME_PALETTES[0])
}

pub fn scene_fps(scene: &str) -> Option<u64> {
    match scene {
        "极光脉冲" | "星轨回廊" | "潮汐流线" => Some(12),
        "电路网格" | "轨道环" => Some(14),
        "量子粒子" => Some(10),
        _ => None,
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub theme: String,
    pub scene: String,
    pub font: String,
    pub font_size: f32,
    pub line_height: f32,
    pub font_weight: f32,
    pub tracking: f32,
    pub word_wrap: bool,
    pub tab_size: usize,
    pub restore_workspace: bool,
    pub still: bool,
    pub sidebar_width: f32,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: THEMES[0].into(),
            scene: SCENES[0].into(),
            font: String::new(),
            font_size: 18.0,
            line_height: 1.2,
            font_weight: 0.5,
            tracking: 0.0,
            word_wrap: true,
            tab_size: 4,
            restore_workspace: true,
            still: false,
            sidebar_width: 244.0,
        }
    }
}

impl Prefs {
    pub fn normalize(&mut self) {
        if !THEMES.contains(&self.theme.as_str()) {
            self.theme = THEMES[0].to_owned();
        }
        if !SCENES.contains(&self.scene.as_str()) {
            self.scene = SCENES[0].to_owned();
        }
        self.font_size = bounded(self.font_size, FONT_SIZE_RANGE, 18.0);
        self.line_height = bounded(self.line_height, LINE_HEIGHT_RANGE, 1.2);
        self.font_weight = bounded(self.font_weight, FONT_WEIGHT_RANGE, 0.5);
        self.tracking = bounded(self.tracking, TRACKING_RANGE, 0.0);
        if !matches!(self.tab_size, 2 | 4 | 8) {
            self.tab_size = 4;
        }
        self.sidebar_width = bounded(self.sidebar_width, (176.0, 540.0), 244.0);
    }

    pub fn gpui_font_weight(&self) -> FontWeight {
        let value = self.font_weight.clamp(0.0, 1.0);
        let weight = if value <= 0.5 {
            100.0 + value * 600.0
        } else {
            400.0 + (value - 0.5) * 1000.0
        };
        FontWeight(weight)
    }

    pub fn font_family(&self) -> &str {
        if self.font.is_empty() {
            "SF Mono"
        } else {
            &self.font
        }
    }
}

fn bounded(value: f32, range: (f32, f32), fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(range.0, range.1)
    } else {
        fallback
    }
}
#[derive(Clone, Copy)]
pub struct Colors {
    pub base: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub edge: Hsla,
    pub text: Hsla,
    pub dim: Hsla,
    pub accent: Hsla,
    pub blue: Hsla,
    pub amber: Hsla,
}
impl Prefs {
    pub fn colors(&self) -> Colors {
        let palette = theme_palette(&self.theme);
        Colors {
            base: rgb(palette.background).into(),
            panel: rgb(palette.sidebar).into(),
            raised: rgb(palette.background).opacity(0.92).into(),
            edge: rgb(palette.file_muted).opacity(0.24).into(),
            text: rgb(palette.file_text).into(),
            dim: rgb(palette.file_muted).into(),
            accent: rgb(palette.swatches[2]).into(),
            blue: rgb(palette.swatches[1]).into(),
            amber: rgb(palette.swatches[3]).into(),
        }
    }
}

pub fn panel(c: Colors) -> Div {
    div()
        .bg(c.panel)
        .border_1()
        .border_color(c.edge)
        .rounded_xl()
        .overflow_hidden()
}

pub fn pill(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .bg(color.opacity(0.11))
        .text_xs()
        .text_color(color)
        .child(text.into())
}

pub fn button(label: impl Into<SharedString>, c: Colors, selected: bool) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(label.clone())
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .px_3()
        .py_1p5()
        .cursor_pointer()
        .text_sm()
        .bg(if selected {
            c.accent.opacity(0.13)
        } else {
            c.raised
        })
        .text_color(if selected { c.accent } else { c.text })
        .hover(move |s| s.bg(c.accent.opacity(0.19)).text_color(c.accent))
        .active(move |s| s.bg(c.accent).text_color(c.base))
        .child(label)
}

fn stroke(
    window: &mut Window,
    points: impl IntoIterator<Item = Point<Pixels>>,
    width: f32,
    color: impl Into<Hsla>,
) {
    let color = color.into();
    let mut points = points.into_iter();
    let Some(start) = points.next() else { return };
    let mut path = PathBuilder::stroke(px(width));
    path.move_to(start);
    for pt in points {
        path.line_to(pt);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn noise(index: usize, channel: usize) -> f32 {
    let mut value = ((index as u64 + 1).wrapping_mul(0x9e3779b97f4a7c15))
        ^ ((channel as u64 + 1).wrapping_mul(0xbf58476d1ce4e5b9));
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58476d1ce4e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d049bb133111eb);
    value ^= value >> 31;
    ((value >> 11) as f64 / 9_007_199_254_740_992.0) as f32
}

fn fill_circle(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    color: impl Into<Hsla>,
) {
    let color = color.into();
    let points = (0..=40)
        .map(|step| {
            let angle = step as f32 / 40.0 * TAU;
            center + point(px(radius * angle.cos()), px(radius * angle.sin()))
        })
        .collect::<Vec<_>>();
    let mut path = PathBuilder::fill();
    path.add_polygon(&points, true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn glow(
    window: &mut Window,
    center: Point<Pixels>,
    radius: f32,
    color: impl Into<Hsla>,
    opacity: f32,
) {
    let color = color.into();
    for step in (1..=18).rev() {
        let fraction = step as f32 / 18.0;
        let strength = 0.08 + 0.66 * (1.0 - fraction).powi(2);
        fill_circle(
            window,
            center,
            radius * fraction,
            color.opacity(opacity * strength),
        );
    }
}

pub fn backdrop(scene: String, t: f32, _c: Colors) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            let pos = |x: f32, y: f32| bounds.origin + point(px(x * w), px(y * h));
            match scene.as_str() {
                "极光脉冲" => draw_aurora(window, pos, w, h, t),
                "电路网格" => draw_circuit(window, pos, w, h, t),
                "量子粒子" => draw_quantum(window, pos, w, h, t),
                "星轨回廊" => draw_star_trails(window, pos, w, h, t),
                "潮汐流线" => draw_tidal_waves(window, pos, w, h, t),
                "轨道环" => draw_orbital_rings(window, pos, w, h, t),
                _ => {}
            }
        },
    )
    .absolute()
    .size_full()
}

fn draw_aurora(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let colors = [rgb(0x47ebc2), rgb(0x6185ff), rgb(0xbf61eb)];
    for index in 0..3 {
        let phase = noise(index, 7) * TAU;
        let baseline = h * (0.30 + index as f32 * 0.20);
        let amplitude = h * (0.06 + index as f32 * 0.012);
        let points = (0..=((w as usize + 40) / 24))
            .map(|step| {
                let x = -20.0 + step as f32 * 24.0;
                let normalized = x / w.max(1.0);
                let y = baseline
                    + amplitude
                        * (normalized * 7.0 + t * (0.12 + index as f32 * 0.04) + phase).sin();
                pos(x / w.max(1.0), y / h.max(1.0))
            })
            .collect::<Vec<_>>();
        stroke(
            window,
            points.iter().copied(),
            18.0,
            colors[index].opacity(0.08),
        );
        stroke(window, points, 1.1, colors[index].opacity(0.16));
    }
}

fn draw_circuit(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let grid = rgb(0x4dc2e0);
    let step = 54.0;
    for x in (0..=(w / step).ceil() as usize).map(|index| index as f32 * step) {
        stroke(
            window,
            [pos(x / w.max(1.0), 0.0), pos(x / w.max(1.0), 1.0)],
            0.55,
            grid.opacity(0.045),
        );
    }
    for y in (0..=(h / step).ceil() as usize).map(|index| index as f32 * step) {
        stroke(
            window,
            [pos(0.0, y / h.max(1.0)), pos(1.0, y / h.max(1.0))],
            0.55,
            grid.opacity(0.045),
        );
    }
    let count = ((w * h / 90_000.0) as usize).clamp(8, 32);
    for index in 0..count {
        let phase = noise(index, 12);
        let x = w * noise(index, 13);
        let y = h * noise(index, 14);
        let pulse = 0.12 + 0.14 * (0.5 + 0.5 * (t * 1.4 + phase * 8.0).sin());
        fill_circle(
            window,
            pos(x / w.max(1.0), y / h.max(1.0)),
            2.0,
            grid.opacity(pulse),
        );
        if index % 2 == 0 {
            stroke(
                window,
                [
                    pos(x / w.max(1.0), y / h.max(1.0)),
                    pos((x + step) / w.max(1.0), y / h.max(1.0)),
                ],
                0.9,
                grid.opacity(0.10),
            );
        }
    }
}

fn draw_quantum(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let palette = [rgb(0x73e6d1), rgb(0x8ca3ff), rgb(0xd18ff5)];
    let count = ((w * h / 38_000.0) as usize).clamp(12, 96);
    for index in 0..count {
        let phase = noise(index, 31) * TAU;
        let base_x = w * noise(index, 32);
        let base_y = h * noise(index, 33);
        let x = base_x + 15.0 * (t * 0.22 + phase).sin();
        let y = base_y + 11.0 * (t * 0.18 + phase * 1.7).cos();
        let pulse = 0.08 + 0.18 * (0.5 + 0.5 * (t * 0.8 + phase).sin());
        let radius = 1.2 + noise(index, 34) * 2.8;
        let center = pos(x / w.max(1.0), y / h.max(1.0));
        let color = palette[index % palette.len()];
        glow(window, center, radius * 5.0, color, pulse);
        fill_circle(
            window,
            center,
            radius,
            color.opacity((pulse + 0.14).min(0.55)),
        );
    }
}

fn draw_star_trails(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let center = pos(0.52, 0.42);
    let count = ((w * h / 52_000.0) as usize).clamp(18, 72);
    for index in 0..count {
        let angle = noise(index, 42) * TAU;
        let radius = 80.0 + noise(index, 43) * w.max(h) * 0.70;
        let arc = 0.12 + noise(index, 44) * 0.42;
        let phase = t * (0.05 + noise(index, 45) * 0.08);
        let start = angle + phase;
        let points = (0..=18)
            .map(|step| {
                let a = start + arc * step as f32 / 18.0;
                let x = f32::from(center.x) + radius * a.cos();
                let y = f32::from(center.y) + radius * a.sin();
                point(px(x), px(y))
            })
            .collect::<Vec<_>>();
        let tint = rgb((((0.56 + noise(index, 46) * 0.25) * 255.0) as u32) << 16
            | (((0.70 + noise(index, 47) * 0.20) * 255.0) as u32) << 8
            | 0xff);
        stroke(
            window,
            points,
            0.6 + noise(index, 49) * 1.2,
            tint.opacity(0.07 + noise(index, 48) * 0.13),
        );
    }
    glow(window, center, w.min(h) * 0.22, rgb(0x596ff2), 0.06);
}

fn draw_tidal_waves(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let colors = [rgb(0x40dbd6), rgb(0x548ffa), rgb(0xa16bed)];
    for index in 0..5 {
        let baseline = h * (0.28 + index as f32 * 0.13);
        let amplitude = h * (0.018 + index as f32 * 0.004);
        let phase = noise(index, 54) * TAU;
        let steps = (w / 18.0).ceil() as usize;
        let points = (0..=steps + 2)
            .map(|step| {
                let x = -12.0 + step as f32 * 18.0;
                let normalized = x / w.max(1.0);
                let y = baseline
                    + amplitude
                        * (normalized * 10.0 + t * (0.16 + index as f32 * 0.025) + phase).sin();
                pos(normalized, y / h.max(1.0))
            })
            .collect::<Vec<_>>();
        let color = colors[index % colors.len()];
        stroke(window, points.iter().copied(), 8.0, color.opacity(0.09));
        stroke(window, points, 0.85, color.opacity(0.19));
    }
}

fn draw_orbital_rings(
    window: &mut Window,
    pos: impl Fn(f32, f32) -> Point<Pixels>,
    w: f32,
    h: f32,
    t: f32,
) {
    let center = pos(0.64, 0.48);
    let min_dimension = w.min(h);
    for index in 0..4 {
        let radius = min_dimension * (0.13 + index as f32 * 0.075);
        let tilt = 0.20 + noise(index, 61) * 0.38;
        let phase = t * (0.14 + index as f32 * 0.04) + noise(index, 62) * TAU;
        let points = (0..=48)
            .map(|step| {
                let angle = phase + step as f32 / 48.0 * TAU;
                point(
                    center.x + px(radius * angle.cos()),
                    center.y + px(radius * angle.sin() * tilt),
                )
            })
            .collect::<Vec<_>>();
        let red = (0.45 + noise(index, 63) * 0.25).clamp(0.0, 1.0);
        let green = (0.72 + noise(index, 64) * 0.18).clamp(0.0, 1.0);
        let tint = rgb(((red * 255.0) as u32) << 16 | ((green * 255.0) as u32) << 8 | 0xec);
        stroke(window, points, 1.0, tint.opacity(0.15));
        let marker_angle = phase + 1.9;
        let marker = point(
            center.x + px(radius * marker_angle.cos()),
            center.y + px(radius * marker_angle.sin() * tilt),
        );
        fill_circle(window, marker, 2.0, tint.opacity(0.65));
    }
    glow(window, center, 34.0, rgb(0x57dcf2), 0.14);
}

pub fn flash(origin: Point<Pixels>, progress: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            let at = |r: f32, a: f32| origin + point(px(r * a.cos()), px(r * a.sin()));
            let fade = (1. - progress).max(0.);
            for i in 0..12 {
                let a = i as f32 * TAU / 12.;
                stroke(
                    window,
                    [at(5. + progress * 19., a), at(11. + progress * 32., a)],
                    1.5,
                    color.opacity(fade),
                );
            }
            stroke(
                window,
                (0..=36).map(|i| at(4. + progress * 27., i as f32 * TAU / 36.)),
                1.,
                color.opacity(fade * 0.8),
            );
        },
    )
    .absolute()
    .size_full()
}

/// A small travelling highlight follows the inner edge, clipped to each card.
pub fn orbit(t: f32, phase: f32, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, (), w, _| {
            let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
            let (xlen, ylen) = ((width - 24.).max(2.), (height - 24.).max(2.));
            let peri = 2. * (xlen + ylen);
            let d = (t * 36. + phase * 100.).rem_euclid(peri);
            let point_at = |i: f32| {
                let n = i.rem_euclid(peri);
                let (x, y) = if n < xlen {
                    (12. + n, 2.)
                } else if n < xlen + ylen {
                    (width - 2., 12. + n - xlen)
                } else if n < 2. * xlen + ylen {
                    (width - 12. - (n - xlen - ylen), height - 2.)
                } else {
                    (2., height - 12. - (n - 2. * xlen - ylen))
                };
                b.origin + point(px(x), px(y))
            };
            for i in 0..16 {
                let f = i as f32 / 16.;
                let a = point_at(d + f * 48.);
                let e = point_at(d + f * 48. + 2.5);
                if f32::from((e.x - a.x).abs()) < 6. && f32::from((e.y - a.y).abs()) < 6. {
                    stroke(w, [a, e], 2., color.opacity(0.16 + 0.7 * f));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn themes_match_the_swift_nullwave_catalog() {
        assert!(THEMES.len() == 12);
        assert!(THEMES[0] == "Phosphor");
        assert!(THEMES[1] == "Catppuccin Mocha");
        assert!(THEMES[2] == "Tokyo Night Night");
        assert!(THEMES[3] == "Dracula");
        assert!(THEMES[4] == "Nord");
        assert!(THEMES[5] == "Gruvbox Dark");
        assert!(THEMES[6] == "Rosé Pine");
        assert!(THEMES[7] == "Kanagawa Wave");
        assert!(THEMES[8] == "One Dark");
        assert!(THEMES[9] == "Solarized Dark");
        assert!(THEMES[10] == "Material Ocean");
        assert!(THEMES[11] == "Ayu Mirage");
    }

    #[::core::prelude::v1::test]
    fn theme_palette_matches_swift_backgrounds_and_file_colors() {
        assert_eq!(theme_palette("Phosphor").background, 0x0b100e);
        assert_eq!(theme_palette("Phosphor").sidebar, 0x101612);
        assert_eq!(
            theme_palette("Phosphor").swatches,
            [0xb1a5ec, 0x82cdb9, 0xb5ff69, 0xeac484, 0xf39c74]
        );
        assert_eq!(theme_palette("Phosphor").file_text, 0xe4eae0);
        assert_eq!(theme_palette("Dracula").background, 0x282a36);
        assert_eq!(theme_palette("Dracula").file_muted, 0x8996bd);
        assert_eq!(theme_palette("Ayu Mirage").sidebar, 0x171b24);
    }

    #[::core::prelude::v1::test]
    fn scenes_match_swift_order_and_frame_rates() {
        assert!(SCENES.len() == 7);
        assert!(SCENES[0] == "纯净深色");
        assert!(SCENES[1] == "极光脉冲");
        assert!(SCENES[2] == "电路网格");
        assert!(SCENES[3] == "量子粒子");
        assert!(SCENES[4] == "星轨回廊");
        assert!(SCENES[5] == "潮汐流线");
        assert!(SCENES[6] == "轨道环");
        assert!(scene_fps("纯净深色").is_none());
        assert!(scene_fps("量子粒子") == Some(10));
        assert!(scene_fps("电路网格") == Some(14));
        assert!(scene_fps("未知背景").is_none());
    }

    #[::core::prelude::v1::test]
    fn preferences_clamp_to_swift_typography_ranges() {
        let mut prefs = Prefs {
            font_size: 50.0,
            line_height: 0.5,
            font_weight: f32::NAN,
            tracking: -2.0,
            tab_size: 3,
            ..Prefs::default()
        };

        prefs.normalize();

        assert_eq!(prefs.font_size, 26.0);
        assert_eq!(prefs.line_height, 1.0);
        assert_eq!(prefs.font_weight, 0.5);
        assert_eq!(prefs.tracking, -0.5);
        assert_eq!(prefs.tab_size, 4);
        assert_eq!(prefs.font_family(), "SF Mono");
        assert_eq!(prefs.gpui_font_weight(), FontWeight(400.0));
    }
}

//! Geometry shared by the Quartz print renderer and the live signal layer.
use super::{ACCENT, color};
use std::{f64::consts::PI, sync::LazyLock};

type Point = (f64, f64);
const SAMPLES: usize = 161;
const STRANDS: usize = 34;
pub(super) const STOPS: [f64; 4] = [0., 0.4, 0.8, 1.];
static RING: LazyLock<[(Point, Point); SAMPLES]> = LazyLock::new(|| {
    std::array::from_fn(|step| {
        let t = step as f64 * (PI / 80.);
        ((2. * t).sin_cos(), (3. * t).sin_cos())
    })
});

pub(super) struct Strand {
    pub points: [Point; SAMPLES],
    pub width: f64,
    pub halo: bool,
    pub colors: [[f64; 4]; 4],
}
pub(super) struct Projection {
    pub center: Point,
    pub scale: f64,
    bearing: Point,
    tilt: Point,
}
impl Projection {
    pub fn new(w: f64, h: f64, (phase, dx, dy): (f64, f64, f64)) -> Self {
        Self {
            center: (w * 0.52, h * 0.5),
            scale: (w * 0.35).min(h * 0.45),
            bearing: (0.26 + 0.37 * phase.sin() + dx * 0.7).sin_cos(),
            tilt: (0.80 + 0.18 * (phase * 2.).sin() + dy * 0.35).sin_cos(),
        }
    }
    pub fn axis(&self) -> [Point; 2] {
        let (x, y) = self.center;
        [
            (x - self.scale, y + self.scale * 0.34),
            (x + self.scale * 0.88, y - self.scale * 0.26),
        ]
    }
    pub fn strands(&self) -> impl Iterator<Item = Strand> {
        let (sb, cb) = self.bearing;
        let (st, ct) = self.tilt;
        let (sk, ck) = (-0.34_f64).sin_cos();
        (0..STRANDS).map(move |strand| {
            let (sa, ca) = (2. * PI * strand as f64 / STRANDS as f64).sin_cos();
            let light = (ca + 1.) * 0.5;
            Strand {
                points: std::array::from_fn(|i| {
                    let ((s, c), (turn, twist)) = RING[i];
                    let r = 0.70 + 0.32 * twist + 0.14 * (ca * twist - sa * turn);
                    let z = 0.43 * turn + 0.19 * (sa * twist + ca * turn);
                    let x = r * (c * cb - s * sb);
                    let y = r * (s * cb + c * sb) * ct - z * st;
                    (
                        self.center.0 + self.scale * (x * ck - y * sk),
                        self.center.1 + self.scale * (x * sk + y * ck),
                    )
                }),
                halo: strand % 7 == 0,
                width: if strand % 6 == 0 { 1.18 } else { 0.68 },
                colors: [
                    [0.47, 0.63, 1., 0.36 + light * 0.36],
                    [0.40, 0.99, 0.86, 0.43 + light * 0.54],
                    color(ACCENT, 0.34 + light * 0.58),
                    [0.95, 0.99, 0.58, 0.55],
                ],
            }
        })
    }
}

// The live canvas blends premultiplied sRGB before converting to an 8-bit
// surface. Drawing 34 individual CGContext clips quantizes every overlap.
type Pixel = [f32; 4];
const MINT: Pixel = [0.40, 0.99, 0.86, 1.];

#[inline]
fn coverage(distance: f32, radius: f32) -> f32 {
    let a = (radius + 0.5 - distance).clamp(0., 1.);
    a * a * (3. - 2. * a)
}

#[inline]
fn blend(pixel: &mut Pixel, src: Pixel, mask: f32) {
    let remaining = 1. - mask * src[3];
    for i in 0..4 {
        pixel[i] = pixel[i] * remaining + mask * src[i];
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Viewport {
    pub width: usize,
    pub height: usize,
    scale: f32,
}
impl Viewport {
    pub fn new(width: f64, height: f64, scale: f64) -> Option<Self> {
        let width = (width * scale).round() as usize;
        let height = (height * scale).round() as usize;
        // The launcher is at most 280 pt high. Bound scratch space even on a
        // spanning desktop and use the Quartz fallback for unusual viewports.
        (width != 0
            && height != 0
            && width.checked_mul(height)? <= 2_097_152
            && (1.0..=3.0).contains(&scale))
        .then_some(Self {
            width,
            height,
            scale: scale as f32,
        })
    }
}

pub(super) struct Raster {
    viewport: Viewport,
    grid: Vec<Pixel>,
    canvas: Vec<Pixel>,
    distance: Vec<f32>,
    touched: Vec<usize>,
}
impl Raster {
    pub fn new(viewport: Viewport) -> Self {
        let Viewport {
            width,
            height,
            scale,
        } = viewport;
        let projection = Projection::new(width as f64, height as f64, (0., 0., 0.));
        let (cx, cy) = projection.center;
        let r = projection.scale as f32;
        let step = (r / 3.).max(18. * scale);
        let line = |d: f32| (d - (d / step).round() * step).abs();
        let mut grid = vec![[0.; 4]; width * height];
        for (y, row) in grid.chunks_exact_mut(width).enumerate() {
            let dy = y as f32 + 0.5 - cy as f32;
            for (x, pixel) in row.iter_mut().enumerate() {
                let dx = x as f32 + 0.5 - cx as f32;
                let t = (dx * dx + dy * dy).sqrt() / r;
                if t >= 1.5 {
                    continue;
                }
                let glow = 0.12 * (1. - t / 1.5);
                let a = 0.23 * ((1.49 - t) / 1.21).clamp(0., 1.);
                let grid = a * coverage(line(dx).min(line(dy)), 0.275 * scale);
                *pixel = MINT.map(|channel| channel * (grid + glow * (1. - grid)));
            }
        }
        Self {
            viewport,
            canvas: vec![[0.; 4]; grid.len()],
            distance: vec![f32::MAX; grid.len()],
            touched: Vec::new(),
            grid,
        }
    }
    // A polyline is one stroke, including where it crosses itself. Keep the
    // closest segment per pixel and reset just the touched region per strand.
    fn segment(&mut self, a: Point, b: Point, extent: f32, first: bool, last: bool) {
        let (x0, y0) = (a.0 as f32, a.1 as f32);
        let (x1, y1) = (b.0 as f32, b.1 as f32);
        let (vx, vy) = (x1 - x0, y1 - y0);
        let len2 = vx * vx + vy * vy;
        if len2 <= f32::EPSILON {
            return;
        }
        let inv = len2.recip();
        let Viewport { width, height, .. } = self.viewport;
        let x_min = (x0.min(x1) - extent + 0.5) as usize;
        let x_max = ((x0.max(x1) + extent + 0.5) as usize).min(width);
        let y_min = (y0.min(y1) - extent + 0.5) as usize;
        let y_max = ((y0.max(y1) + extent + 0.5) as usize).min(height);
        for y in y_min..y_max {
            let dy = y as f32 + 0.5 - y0;
            for x in x_min..x_max {
                let dx = x as f32 + 0.5 - x0;
                let u = (dx * vx + dy * vy) * inv;
                let t = u.clamp(0., 1.);
                let (rx, ry) = (dx - t * vx, dy - t * vy);
                let d2 = rx * rx + ry * ry;
                if d2 >= extent * extent {
                    continue;
                }
                let i = y * width + x;
                let mut d = d2.sqrt();
                // SignalDisplay ends the path with a line back to the first
                // sample. Its butt caps are distinct even at that shared point.
                if first || last {
                    let along = if first { -u } else { u - 1. };
                    d = d.max(along * len2.sqrt() + (extent - 0.5));
                }
                if d < self.distance[i] {
                    if self.distance[i] == f32::MAX {
                        self.touched.push(i);
                    }
                    self.distance[i] = d;
                }
            }
        }
    }
    fn stroke(&mut self, strand: &Strand, radius: f32) {
        for (i, pair) in strand.points.windows(2).enumerate() {
            self.segment(pair[0], pair[1], radius + 0.5, i == 0, i == SAMPLES - 2);
        }
    }
    pub fn render(
        &mut self,
        input: (f64, f64, f64),
        cancelled: impl Fn() -> bool,
    ) -> Option<Vec<u8>> {
        let Viewport {
            width,
            height,
            scale,
        } = self.viewport;
        self.canvas.copy_from_slice(&self.grid);
        let projection = Projection::new(width as f64, height as f64, input);
        let [(x0, y0), (x1, y1)] = projection.axis();
        let (dx, dy) = ((x1 - x0) as f32, (y1 - y0) as f32);
        let inv = (dx * dx + dy * dy).recip();
        for strand in projection.strands() {
            if cancelled() {
                return None;
            }
            let radius = strand.width as f32 * scale / 2.;
            let halo = 1.5 * scale;
            if strand.halo {
                self.stroke(&strand, halo);
                for i in self.touched.drain(..) {
                    let d = std::mem::replace(&mut self.distance[i], f32::MAX);
                    blend(&mut self.canvas[i], MINT, 0.075 * coverage(d, halo));
                }
            }
            self.stroke(&strand, radius);
            let colors = strand
                .colors
                .map(|[r, g, b, a]| [r * a, g * a, b * a, a].map(|v| v as f32));
            for i in self.touched.drain(..) {
                let d = std::mem::replace(&mut self.distance[i], f32::MAX);
                let pixel = &mut self.canvas[i];
                if d >= radius + 0.5 {
                    continue;
                }
                let x = (i % width) as f32 + 0.5 - x0 as f32;
                let y = (i / width) as f32 + 0.5 - y0 as f32;
                let u = ((dx * x + dy * y) * inv).clamp(0., 1.);
                let j = if u < STOPS[1] as f32 {
                    0
                } else if u < STOPS[2] as f32 {
                    1
                } else {
                    2
                };
                let t = (u - STOPS[j] as f32) / (STOPS[j + 1] - STOPS[j]) as f32;
                let src = std::array::from_fn(|k| colors[j][k] * (1. - t) + colors[j + 1][k] * t);
                blend(pixel, src, coverage(d, radius));
            }
        }
        let mut bgra = Vec::with_capacity(self.canvas.len() * 4);
        for &[r, g, b, a] in &self.canvas {
            bgra.extend_from_slice(&[b, g, r, a].map(|c| (c * 255. + 0.5) as u8));
        }
        Some(bgra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backing_dimensions_are_bounded_and_pixel_aligned() {
        assert!(Viewport::new(1., 0., 2.).is_none());
        assert!(Viewport::new(1e20, 280., 2.).is_none());
        assert!(Viewport::new(6000., 280., 2.).is_none());
        let view = Viewport::new(595.5, 280., 2.).unwrap();
        assert_eq!((view.width, view.height), (1191, 560));
    }
    #[test]
    fn trace_uses_one_antialiasing_pixel() {
        assert_eq!(coverage(0.1, 0.68), 1.);
        assert_eq!(coverage(1.25, 1.25), 0.5);
        assert_eq!(coverage(1.2, 0.68), 0.);
    }
    #[test]
    fn trace_can_resume_after_cancellation_and_return_to_rest() {
        let mut raster = Raster::new(Viewport::new(100., 61., 2.).unwrap());
        let paint = |raster: &mut Raster, input| raster.render(input, || false).unwrap();
        let rest = paint(&mut raster, (0., 0., 0.));
        assert_eq!(rest.len(), 200 * 122 * 4);
        assert!(
            rest.chunks_exact(4)
                .all(|p| p[..3].iter().all(|c| *c <= p[3]))
        );
        assert_eq!(&rest[..4], &[0; 4]);
        let phase = (PI / 4., 0.25, -0.25);
        let n = std::cell::Cell::new(0);
        assert!(
            raster
                .render(phase, || {
                    n.set(n.get() + 1);
                    n.get() == 5
                })
                .is_none()
        );
        assert_ne!(rest, paint(&mut raster, phase));
        assert_eq!(rest, paint(&mut raster, (0., 0., 0.)));
    }
}

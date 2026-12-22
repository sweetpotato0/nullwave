//! Verify stored macOS captures without starting either GUI process.
use super::*;
use std::{fmt::Write as _, fs};

fn check_border(frame: &RgbaImage) -> Result<()> {
    let (width, height) = frame.dimensions();
    for (x, y, pixel) in frame.enumerate_pixels() {
        let border = x == 0 || x + 1 == width || y == 0 || y + 1 == height;
        let v = if border { 255 } else { 0 };
        ensure!(
            *pixel == Rgba([v, v, v, 255]),
            "invalid one-pixel border at {x},{y}"
        );
    }
    Ok(())
}

#[derive(Default)]
struct Stats {
    different: usize,
    max: u8,
    worst: usize,
    over_ten: usize,
    original: [u8; 4],
    candidate: [u8; 4],
}

// Independently verify the stored binary mask. No channel tolerance, cropping,
// resampling, profile conversion, or omission of pixels that vary across launches.
fn measure(a: &RgbaImage, b: &RgbaImage, mask: Option<&RgbaImage>) -> Result<Stats> {
    ensure!(a.dimensions() == b.dimensions(), "image dimensions differ");
    if let Some(mask) = mask {
        ensure!(mask.dimensions() == a.dimensions(), "wrong mask size");
    }
    let mut s = Stats::default();
    for (i, (p, q)) in a.pixels().zip(b.pixels()).enumerate() {
        let changed = p != q;
        if let Some(mask) = mask {
            let color = if changed {
                [255, 64, 100, 255]
            } else {
                [0, 0, 0, 255]
            };
            ensure!(
                mask.as_raw()[i * 4..i * 4 + 4] == color,
                "incorrect diff mask at pixel {i}"
            );
        }
        if changed {
            let delta = (0..4).map(|c| p[c].abs_diff(q[c])).max().unwrap();
            s.different += 1;
            s.over_ten += usize::from(delta > 10);
            if delta > s.max {
                s.max = delta;
                s.worst = i;
                s.original = p.0;
                s.candidate = q.0;
            }
        }
    }
    Ok(s)
}

fn verify_capture(
    dir: &Path,
    name: &str,
    backend: &str,
    reference: &RgbaImage,
) -> Result<(RgbaImage, Stats)> {
    let candidate = read_pair(dir, name, backend, reference.dimensions())?;
    let path = dir.join(format!("{name}.{backend}.diff.png"));
    let mask = image::open(&path).with_context(|| path.display().to_string())?;
    let mask = mask.as_rgba8().context("expected an RGBA8 mask")?;
    let stats =
        measure(reference, &candidate, Some(mask)).with_context(|| path.display().to_string())?;
    Ok((candidate, stats))
}

fn verdict(baseline: usize, candidate: usize, first: usize, second: usize) -> &'static str {
    if baseline != 0 || candidate != 0 {
        "unstable"
    } else if first != 0 || second != 0 {
        "different"
    } else {
        "exact"
    }
}

fn rgba(value: [u8; 4]) -> String {
    let [r, g, b, a] = value;
    format!("{r},{g},{b},{a}")
}

fn fields(s: &Stats, width: u32) -> String {
    let (x, y) = (s.worst % width as usize, s.worst / width as usize);
    let (original, candidate) = if s.different > 0 {
        (rgba(s.original), rgba(s.candidate))
    } else {
        ("-".into(), "-".into())
    };
    format!(
        "{}\t{}\t{x}\t{y}\t{}\t{original}\t{candidate}",
        s.different, s.max, s.over_ten
    )
}

pub(super) fn run() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target");
    let primary = dir.join("windows");
    let second = dir.join("recheck-windows");
    let mut table = String::from(
        "fixture\twidth\theight\tmode\tbackend\tdifferent\tmax_delta\tmax_x\tmax_y\tover_10\toriginal_rgba\tcandidate_rgba\tsecond_different\tsecond_max_delta\tsecond_max_x\tsecond_max_y\tsecond_over_10\tsecond_original_rgba\tsecond_candidate_rgba\tbaseline_diff\tcandidate_diff\tstatus\n",
    );
    let mut unstable = 0;
    let mut candidate_changes = 0;
    let mut mismatches = 0;
    let mut checked = 0;
    for (sample, scale) in std::iter::once((EDGE_SAMPLE, 2)).chain(Suite::All.fixtures()) {
        if scale != 2 {
            continue;
        }
        let name = format!("{}@2x", sample.name);
        let (w, h) = (sample.width * 2, sample.height * 2);
        let a = reference(&primary, &name, (w, h))?;
        let b = reference(&second, &name, (w, h))?;
        if sample.scene == Scene::Edges {
            check_border(&a)?;
            check_border(&b)?;
            check_border(&read_pair(&primary, &name, "gpui", (w, h))?)?;
            check_border(&read_pair(&second, &name, "gpui", (w, h))?)?;
            continue;
        }
        let baseline = measure(&a, &b, None)?;
        unstable += usize::from(baseline.different != 0);
        let desktop = matches!(sample.scene, Scene::Desktop | Scene::PlainDesktop);
        let mut modes = vec![
            ("layers", "layers-gpui"),
            (
                "rust",
                if sample.scene == Scene::Base {
                    "gpui"
                } else {
                    "quartz-gpui"
                },
            ),
            ("host", "swiftui-host-gpui"),
        ];
        if desktop {
            modes.push(("symbols", "symbols-quartz-gpui"));
        }
        if DIRECT.iter().any(|s| s.name == sample.name) {
            modes.push(("direct", "gpui"));
        }
        for (mode, backend) in modes {
            let (first, s) = verify_capture(&primary, &name, backend, &a)?;
            let (next, t) = verify_capture(&second, &name, backend, &b)?;
            let changed = measure(&first, &next, None)?.different;
            candidate_changes += usize::from(changed != 0);
            let status = verdict(baseline.different, changed, s.different, t.different);
            checked += 1;
            mismatches += usize::from(status == "different");
            writeln!(
                table,
                "{name}\t{w}\t{h}\t{mode}\t{backend}\t{}\t{}\t{}\t{changed}\t{status}",
                fields(&s, w),
                fields(&t, w),
                baseline.different
            )?;
        }
    }
    fs::write(dir.join("audit.tsv"), &table)?;
    fs::write(
        dir.join("audit.html"),
        include_str!("../viewer.html").replace("{{CAPTURES}}", &table),
    )?;
    eprintln!(
        "Verified {checked} candidate comparisons over two launches and the border. See target/audit.html"
    );
    ensure!(
        unstable == 0 && candidate_changes == 0 && mismatches == 0,
        "{unstable} unstable baseline fixtures, {candidate_changes} unstable candidates, {mismatches} stable but differing comparisons"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_identical_stable_launches_pass() {
        assert_eq!(verdict(0, 0, 0, 0), "exact");
        assert_eq!(verdict(0, 0, 1, 1), "different");
        assert_eq!(verdict(0, 0, 0, 1), "different");
        assert_eq!(verdict(0, 1, 0, 1), "unstable");
        assert_eq!(verdict(1, 0, 0, 1), "unstable");
        assert_eq!(verdict(1, 1, 0, 0), "unstable");
    }

    #[test]
    fn reject_clipped_or_filled_control() {
        let mut frame = RgbaImage::from_pixel(4, 3, Rgba([255; 4]));
        assert!(check_border(&frame).is_err());
        for x in 1..=2 {
            frame[(x, 1)] = Rgba([0, 0, 0, 255]);
        }
        check_border(&frame).unwrap();
        frame[(0, 1)][0] -= 1;
        assert!(check_border(&frame).is_err());
    }

    #[test]
    fn reject_stale_mask_and_record_alpha_difference() {
        let a = RgbaImage::from_pixel(2, 1, Rgba([0, 0, 0, 255]));
        let mut b = a.clone();
        b[(1, 0)][3] = 254;
        let mut mask = a.clone();
        assert!(measure(&a, &b, Some(&mask)).is_err());
        mask[(1, 0)] = Rgba([255, 64, 100, 255]);
        let result = measure(&a, &b, Some(&mask)).unwrap();
        assert_eq!((result.different, result.max, result.worst), (1, 1, 1));
        assert_eq!(fields(&result, 2), "1\t1\t1\t0\t0\t0,0,0,255\t0,0,0,254");
    }
}

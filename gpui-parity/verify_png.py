"""Independently recompute the window report from the PNGs using Pillow and NumPy."""
import csv
from collections import Counter
from pathlib import Path

import numpy as np
from PIL import Image


TARGET = Path(__file__).resolve().parent / "target"
RUNS = (TARGET / "windows", TARGET / "recheck-windows")
FIELDS = "different max_delta max_x max_y over_10 original_rgba candidate_rgba".split()
HEADER = (
    "fixture width height mode backend".split()
    + FIELDS
    + ["second_" + k for k in FIELDS]
    + "baseline_diff candidate_diff status".split()
)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def read(path):
    with path.open("rb") as stream:
        header = stream.read(26)
    require(header[24:26] in (b"\x08\x02", b"\x08\x06"), f"Expected RGB8 or RGBA8: {path}")
    with Image.open(path) as image:
        require(image.format == "PNG", f"Expected PNG: {path}")
        return np.asarray(image.convert("RGBA"))


def pair(name, backend):
    frames = []
    for directory in RUNS:
        path = directory / f"{name}.{backend}.png"
        frame = read(path)
        repeat = read(directory / "repeat" / path.name)
        require(np.array_equal(frame, repeat), f"Repeat mismatch: {path}")
        frames.append(frame)
    require(frames[0].shape == frames[1].shape, f"Resize between runs: {name}/{backend}")
    changed = np.count_nonzero(np.any(frames[0] != frames[1], axis=2))
    return frames, changed


def measure(a, b, mask_path):
    mask = read(mask_path)
    require(a.shape == b.shape == mask.shape, f"Wrong image size: {mask_path}")
    delta = np.abs(a.astype(np.int16) - b).max(axis=2)
    colors = np.array([[0, 0, 0, 255], [255, 64, 100, 255]], dtype=np.uint8)
    require(np.array_equal(colors[(delta != 0).astype(np.uint8)], mask), f"Bad mask: {mask_path}")
    y, x = np.unravel_index(delta.argmax(), delta.shape)

    def rgba(frame):
        return ",".join(map(str, frame[y, x])) if delta[y, x] else "-"

    return [np.count_nonzero(delta), delta[y, x], x, y, np.count_nonzero(delta > 10), rgba(a), rgba(b)]


def modes(name):
    yield "layers", "layers-gpui"
    yield "rust", "gpui" if name == "base@2x" else "quartz-gpui"
    yield "host", "swiftui-host-gpui"
    if name.startswith("desktop"):
        yield "symbols", "symbols-quartz-gpui"
    if name in ("base@2x", "mark@2x", "index@2x", "keycap@2x"):
        yield "direct", "gpui"


def regions(a, b):
    # Physical pixels, half-open intervals. The figures cover the entire
    # 1340 x 824 pt desktop, including the outer margins and divider.
    require(a.shape == (1648, 2680, 4), "Unexpected default window dimensions")
    different = np.any(a != b, axis=2)
    areas = {
        "top": different[:88],
        "sidebar": different[88:1580, :504],
        "launcher-left": different[88:648, 504:1478],
        "launcher-right": different[88:648, 1478:2668],
        "tools": different[648:1580, 504:2668],
        "right-margin": different[88:1580, 2668:],
        "bottom": different[1580:],
    }
    counts = {key: np.count_nonzero(area) for key, area in areas.items()}
    require(sum(counts.values()) == np.count_nonzero(different), "Incomplete region counts")
    return counts


def main():
    with (TARGET / "audit.tsv").open(encoding="utf-8", newline="") as source:
        reader = csv.reader(source, delimiter="\t")
        require(next(reader) == HEADER, "Unexpected TSV schema")
        rows = list(reader)
    report = {(r[0], r[3]): r for r in rows}
    require(len(rows) == len(report) == 170, "Missing or duplicate comparisons")
    expected_edge = np.zeros((1648, 2680, 4), dtype=np.uint8)
    expected_edge[:, :, 3] = 255
    expected_edge[[0, -1], :] = 255
    expected_edge[:, [0, -1]] = 255
    for backend in ("swift", "gpui"):
        frames, _ = pair("edges@2x", backend)
        for frame in frames:
            require(np.array_equal(frame, expected_edge), f"Border mismatch: {backend}")

    names = sorted(
        p.name.removesuffix(".swift.png") for p in RUNS[0].glob("*@2x.swift.png")
        if p.name != "edges@2x.swift.png"
    )
    require(len(names) == 46, "Expected 46 reference fixtures")
    counts = Counter()
    for name in names:
        references, baseline = pair(name, "swift")
        height, width, _ = references[0].shape
        if baseline:
            y, x = np.where(np.any(references[0] != references[1], axis=2))
            print(f"Original changed: {name} ({baseline} px), x={x.min()}..{x.max()}, y={y.min()}..{y.max()}")
        for mode, backend in modes(name):
            candidates, change = pair(name, backend)
            first, second = [
                measure(a, b, directory / f"{name}.{backend}.diff.png")
                for a, b, directory in zip(references, candidates, RUNS)
            ]
            status = "different" if first[0] or second[0] else "exact"
            if change or baseline:
                status = "unstable"
            actual = [name, width, height, mode, backend, *first, *second, baseline, change, status]
            require(list(map(str, actual)) == report.pop((name, mode)), f"TSV mismatch: {name}/{mode}")
            if mode == "layers" and name in ("desktop@2x", "desktop-plain@2x"):
                print(name, "first launch, layers:", regions(references[0], candidates[0]))
            counts[status] += 1
    require(not report, "Unexpected TSV rows")
    print(f"PNG and report agree on {len(rows)} comparisons, {len(HEADER)} fields each. {dict(counts)}")


if __name__ == "__main__":
    main()

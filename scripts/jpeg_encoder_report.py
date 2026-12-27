#!/usr/bin/env python3
"""Turn `cargo run --release -p compress-core --example jpeg_ab` rows into size comparisons at equal score.

For each image and encoder, score and log(size) are interpolated between the measured qualities, then the lowest whole
quality that reaches a target score is taken, as the engine's quality search does. Sizes are compared per image and
averaged per image type (geometric mean). Negative = the first encoder's files are smaller.

scripts/jpeg_encoder_images.json holds each test image's title, source page and licence, for the lists on the site.

Usage: scripts/jpeg_encoder_report.py results.tsv [--site docs/_data/jpeg_encoders.json]
"""
import collections, csv, json, math, os, statistics, sys

# "auto" chroma at a fixed quality: 4:4:4 from this quality up, 4:2:0 below (full_chroma_from() in jpeg_pipeline.rs).
FULL_CHROMA_FROM = {"jpegli": 75, "mozjpeg": 90}
# "auto" chroma when searching for a score: both are tried from this target up; below it, 4:2:0 first and 4:4:4 only if
# 4:2:0 needs at least this quality (BOTH_CHROMA_TARGET and struggles_from() in quality_search.rs).
BOTH_CHROMA_TARGET, STRUGGLES_FROM = 80, {"jpegli": 80, "mozjpeg": 85}
SS2_TARGETS = [50, 60, 70, 80, 85, 88, 90]
BA_TARGETS = [3.0, 2.0, 1.5, 1.0, 0.7]
SITE_TARGETS = [50, 60, 70, 80, 88]
TYPES = [  # benchmark category -> row on the site
    ("Photos", ["photo-pro", "photo-wiki", "photo-kodak"]),
    ("Photos that were already JPEGs", ["photo-from-jpeg"]),
    ("Texture close-ups", ["texture"]),
    ("Objects on white", ["cutout"]),
    ("Game screenshots", ["game"]),
    ("Web page screenshots", ["screenshot-web"]),
    ("Icons", ["icon"]),
]


def load(path):
    rows, cats = collections.defaultdict(list), {}
    for r in csv.DictReader(open(path), delimiter="\t"):
        cats[r["image"]] = r["category"]
        rows[r["image"], r["encoder"], r["sub"]].append((int(r["q"]), float(r["ss2"]), -float(r["ba3"]), math.log(int(r["bytes"]))))
    curves = {}
    for key, pts in rows.items():
        pts.sort()
        c = curves[key] = {}
        for a, b in zip(pts, pts[1:]):
            for q in range(a[0], b[0] + 1):
                t = (q - a[0]) / (b[0] - a[0])
                c[q] = {"ss2": a[1] + t * (b[1] - a[1]), "ba3": a[2] + t * (b[2] - a[2]), "size": a[3] + t * (b[3] - a[3])}
    return curves, cats


def find(curves, image, encoder, sub, metric, target):
    """(lowest quality that reaches the target, its log(bytes)), or (None, None)"""
    for q in sorted(curves[image, encoder, "444"]):
        s = sub if sub != "auto" else ("444" if q >= FULL_CHROMA_FROM[encoder] else "420")
        p = curves[image, encoder, s][q]
        if p[metric] >= target:
            return q, p["size"]
    return None, None


def log_size(curves, image, encoder, sub, metric, target):
    """log(bytes) needed for the target, or None. "best" = the smaller of both chroma modes."""
    full, half = (find(curves, image, encoder, s, metric, target) for s in ("444", "420"))
    smaller = min((x for x in (full[1], half[1]) if x is not None), default=None)
    if sub == "best":
        return smaller
    if sub == "auto" and metric == "ss2":
        return smaller if target >= BOTH_CHROMA_TARGET or half[0] is None or half[0] >= STRUGGLES_FROM[encoder] else half[1]
    return find(curves, image, encoder, sub, metric, target)[1]


def compare(curves, images, a, b, metric, target):
    """(mean % size difference, 95% interval half-width in points, images where a is smaller, images compared)"""
    d = []
    for i in images:
        x, y = log_size(curves, i, *a, metric, target), log_size(curves, i, *b, metric, target)
        if x is not None and y is not None:
            d.append(x - y)
    if len(d) < 2:
        return None
    m = sum(d) / len(d)
    ci = 1.96 * math.sqrt(sum((v - m) ** 2 for v in d) / (len(d) - 1) / len(d))
    return (math.exp(m) - 1) * 100, ci * 100, sum(v < 0 for v in d), len(d)


def main():
    curves, cats = load(sys.argv[1])
    groups = [(n, [i for i in cats if cats[i] in cs]) for n, cs in TYPES] + [("All images", list(cats))]
    for metric, targets, name in (("ss2", SS2_TARGETS, "SSIMULACRA2"), ("ba3", [-t for t in BA_TARGETS], "Butteraugli 3-norm")):
        for title, a, b in (("jpegli (auto) vs mozjpeg (auto)", ("jpegli", "auto"), ("mozjpeg", "auto")),
                            ("jpegli vs mozjpeg, the smaller of 4:4:4 and 4:2:0 for each image", ("jpegli", "best"), ("mozjpeg", "best")),
                            ("jpegli vs mozjpeg, both 4:4:4", ("jpegli", "444"), ("mozjpeg", "444")),
                            ("jpegli vs mozjpeg, both 4:2:0", ("jpegli", "420"), ("mozjpeg", "420"))):
            print(f"\n### {name}: {title}\n")
            print("| Images | " + " | ".join(f"{abs(t):g}" for t in targets) + " |\n| --- |" + " --- |" * len(targets))
            for g, images in groups:
                cells = [compare(curves, images, a, b, metric, t) for t in targets]
                print(f"| {g} ({len(images)}) | " + " | ".join(f"{c[0]:+.1f}% ±{c[1]:.1f} ({c[2]}/{c[3]})" if c else "–" for c in cells) + " |")
    if "--site" in sys.argv:
        with open(sys.argv[sys.argv.index("--site") + 1], "w") as f:
            json.dump(site_data(curves, cats, groups), f, ensure_ascii=False, separators=(",", ":"))
            f.write("\n")


def site_data(curves, cats, groups):
    """What the charts and tables on the docs site show (docs/jpeg-encoders.md, docs/assets/encoder-charts.js)."""
    new, moz = ("jpegli", "auto"), ("mozjpeg", "auto")
    images = list(cats)
    about = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "jpeg_encoder_images.json")))
    rows, kinds = [], []
    for g, members in groups:
        cells = []
        for t in SITE_TARGETS:
            c = compare(curves, members, new, moz, "ss2", t)
            cells.append({"target": t, "pct": round(c[0]), "abs": abs(round(c[0])), "wins": c[2], "n": c[3]})
        rows.append({"name": g, "n": len(members), "cells": cells})
    # Every image: its source, and jpegli's file size against mozjpeg's at Smaller (70) and Visually lossless (88).
    for g, members in groups[:-1]:
        listed = []
        for i in members:
            r = {"title": about[i]["title"], "url": about[i]["url"], "license": about[i]["license"]}
            for t in (70, 88):
                x, y = log_size(curves, i, *new, "ss2", t), log_size(curves, i, *moz, "ss2", t)
                r[f"s{t}"] = None if x is None or y is None else round((math.exp(x - y) - 1) * 100, 1)
            listed.append(r)
        sizes = [round(compare(curves, members, new, moz, "ss2", t)[0], 1) for t in range(50, 91, 2)]
        kinds.append({"name": g, "by_score": sizes, "images": sorted(listed, key=lambda r: r["title"].lower())})
    # Size against mozjpeg at equal score, and jpegli's 4:2:0 against its own 4:4:4.
    photos = [i for i in images if cats[i].startswith("photo") or cats[i] == "texture"]
    graphics = [i for i in images if i not in photos]
    by_score = []
    for t in range(50, 91, 2):
        p, g = (compare(curves, x, new, moz, "ss2", t) for x in (photos, graphics))
        a = compare(curves, images, new, moz, "ss2", t)
        c = compare(curves, images, ("jpegli", "420"), ("jpegli", "444"), "ss2", t)
        by_score.append({"score": t, "all": round(a[0], 1), "photos": round(p[0], 1), "graphics": round(g[0], 1), "half": round(c[0], 1)})
    # Size at an equal Butteraugli distance (the second measure), each encoder with its better chroma.
    by_ba = []
    for t in range(6, 31, 2):
        r = compare(curves, images, ("jpegli", "best"), ("mozjpeg", "best"), "ba3", -t / 10)
        by_ba.append({"ba": t / 10, "all": round(r[0], 1), "wins": r[2], "n": r[3]})
    # The same quality number in both encoders: median score, and mean size difference.
    by_quality = []
    for q in range(20, 96, 5):
        p = {}
        for enc in ("jpegli", "mozjpeg"):
            sub = "444" if q >= FULL_CHROMA_FROM[enc] else "420"
            p[enc] = [curves[i, enc, sub][q] for i in images]
        d = [a["size"] - b["size"] for a, b in zip(p["jpegli"], p["mozjpeg"])]
        by_quality.append({"q": q, "jpegli": round(statistics.median(x["ss2"] for x in p["jpegli"]), 1),
                           "mozjpeg": round(statistics.median(x["ss2"] for x in p["mozjpeg"]), 1),
                           "size": round((math.exp(sum(d) / len(d)) - 1) * 100)})
    return {"images": len(cats), "targets": SITE_TARGETS, "rows": rows, "photos": len(photos), "graphics": len(graphics), "by_score": by_score, "by_ba": by_ba, "kinds": kinds, "by_quality": by_quality}


main()

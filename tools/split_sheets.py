#!/usr/bin/env python3
"""Split a sparrow bin-mode strip-packing solution into independent fixed-width sheets.

Sparrow (in --bin-width mode) packs all parts into one long strip that is partitioned by
full-height "cut bars" (quality-0 holes) every `pitch = bin_width + bar_kerf` units, so no part
straddles a sheet boundary. This tool slices that strip back into individual `bin_width x strip_height`
sheets, verifies the no-straddle invariant for every part, and reports sheet count + utilisation.

Input  : output/final_<name>.json  (sparrow's ExtSPOutput: flattened instance + `solution`)
Outputs: output/sheets/sheet_<k>.svg  per sheet (parts in sheet-local coords on a bin_width x H frame)
         output/sheets/sheets.json    machine-readable assignment

Usage:
  tools/split_sheets.py --json output/final_lap_order.json --bin-width 596 --bar-kerf 1.0
"""
import argparse
import json
import math
import os
import sys


def transform_polygon(pts, rotation_deg, translation):
    """Apply sparrow's external transformation: rotation (degrees) about the origin, then translation.

    Matches jagua-rs `ExtTransformation` (rotation followed by translation), applied to the item's
    original input shape vertices.
    """
    r = math.radians(rotation_deg)
    c, s = math.cos(r), math.sin(r)
    tx, ty = translation
    return [(x * c - y * s + tx, x * s + y * c + ty) for x, y in pts]


def shape_points(shape):
    """Extract outer-boundary vertices from an ExtShape dict (simple_polygon / rectangle / polygon)."""
    t = shape["type"]
    data = shape["data"]
    if t == "simple_polygon":
        return [(float(x), float(y)) for x, y in data]
    if t == "rectangle":
        x0, y0 = data["x_min"], data["y_min"]
        w, h = data["width"], data["height"]
        return [(x0, y0), (x0 + w, y0), (x0 + w, y0 + h), (x0, y0 + h)]
    if t == "polygon":
        return [(float(x), float(y)) for x, y in data["outer"]]
    raise ValueError(f"unsupported shape type: {t}")


def polygon_area(pts):
    """Absolute area of a simple polygon via the shoelace formula."""
    a = 0.0
    n = len(pts)
    for i in range(n):
        x0, y0 = pts[i]
        x1, y1 = pts[(i + 1) % n]
        a += x0 * y1 - x1 * y0
    return abs(a) * 0.5


def svg_for_sheet(parts, bin_width, strip_height):
    """Render one sheet's parts (already in sheet-local coords) onto a bin_width x strip_height frame.

    SVG y grows downward, so flip via a group transform to keep the y-up orientation sparrow uses.
    """
    pad = 10
    lines = [
        f'<svg xmlns="http://www.w3.org/2000/svg" '
        f'viewBox="{-pad} {-pad} {bin_width + 2 * pad} {strip_height + 2 * pad}">',
        f'  <g transform="translate(0,{strip_height}) scale(1,-1)">',
        f'    <rect x="0" y="0" width="{bin_width}" height="{strip_height}" '
        f'fill="#f7f7f7" stroke="#222" stroke-width="0.8"/>',
    ]
    for p in parts:
        d = " ".join(f"{x:.4f},{y:.4f}" for x, y in p["local_points"])
        lines.append(
            f'    <polygon points="{d}" fill="#4e79a7" fill-opacity="0.75" '
            f'stroke="#1b3a5c" stroke-width="0.4"/>'
        )
    lines += ["  </g>", "</svg>"]
    return "\n".join(lines)


def main():
    ap = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--json", default="output/final_lap_order.json", help="sparrow output JSON")
    ap.add_argument("--bin-width", type=float, required=True,
                    help="sheet width B (matches the run's --bin-width)")
    ap.add_argument("--bar-kerf", type=float, default=1.0,
                    help="cut bar width K (matches the run's --bar-kerf)")
    ap.add_argument("--out-dir", default="output/sheets",
                    help="output directory for per-sheet SVGs + sheets.json")
    ap.add_argument("--tol", type=float, default=1e-2,
                    help="tolerance for the straddle invariant (units)")
    args = ap.parse_args()

    B, K = args.bin_width, args.bar_kerf
    P = B + K
    tol = args.tol

    with open(args.json) as f:
        doc = json.load(f)

    # ExtSPOutput flattens the instance at the top level and nests the solution under "solution".
    strip_height = float(doc["strip_height"])
    items_by_id = {int(it["id"]): it for it in doc["items"]}
    placed = doc["solution"]["layout"]["placed_items"]
    strip_width = float(doc["solution"]["strip_width"])

    print(f"[split] input={args.json}")
    print(f"[split] bin_width={B} bar_kerf={K} pitch={P} strip_height={strip_height}")
    print(f"[split] final strip_width={strip_width:.3f}  placed items={len(placed)}")

    sheets = {}        # lane -> list of part records
    violations = []
    worst_local_min = math.inf
    worst_local_max = -math.inf
    worst_y_min = math.inf
    worst_y_max = -math.inf
    total_part_area = 0.0

    for pl in placed:
        item_id = int(pl["item_id"])
        rot = float(pl["transformation"]["rotation"])
        tx, ty = pl["transformation"]["translation"]
        base_pts = shape_points(items_by_id[item_id]["shape"])
        world_pts = transform_polygon(base_pts, rot, (tx, ty))

        xs = [p[0] for p in world_pts]
        ys = [p[1] for p in world_pts]
        min_x, max_x = min(xs), max(xs)
        min_y, max_y = min(ys), max(ys)

        # Lane index from each x-edge; a straddling part yields two different lanes.
        lane_min = math.floor((min_x + tol) / P)
        lane_max = math.floor((max_x - tol) / P)
        lane = lane_min

        area = polygon_area(world_pts)
        total_part_area += area

        local_pts = [(x - lane * P, y) for x, y in world_pts]
        local_min_x, local_max_x = min_x - lane * P, max_x - lane * P

        worst_local_min = min(worst_local_min, local_min_x)
        worst_local_max = max(worst_local_max, local_max_x)
        worst_y_min = min(worst_y_min, min_y)
        worst_y_max = max(worst_y_max, max_y)

        # Invariant: a part lives entirely inside one lane [lane*P, lane*P + B], within [0, H] in y.
        if lane_min != lane_max:
            violations.append((item_id, "straddles bar",
                               f"min_x={min_x:.3f} max_x={max_x:.3f} "
                               f"lane_min={lane_min} lane_max={lane_max}"))
        elif local_min_x < -tol or local_max_x > B + tol:
            violations.append((item_id, "out of lane width",
                               f"local_x in [{local_min_x:.3f}, {local_max_x:.3f}] (allowed [0, {B}])"))
        elif min_y < -tol or max_y > strip_height + tol:
            violations.append((item_id, "out of strip height",
                               f"y in [{min_y:.3f}, {max_y:.3f}] (allowed [0, {strip_height}])"))

        sheets.setdefault(lane, []).append({
            "item_id": item_id,
            "rotation": rot,
            "translation_local": [tx - lane * P, ty],
            "local_points": local_pts,
            "area": area,
        })

    if violations:
        print(f"\n[split] FAIL: {len(violations)} part(s) violated the no-straddle invariant:",
              file=sys.stderr)
        for item_id, reason, det in violations:
            print(f"  item {item_id}: {reason} -- {det}", file=sys.stderr)
        sys.exit(1)

    n_sheets = (max(sheets) + 1) if sheets else 0
    empty_lanes = [k for k in range(n_sheets) if k not in sheets]
    sheet_area = B * strip_height

    os.makedirs(args.out_dir, exist_ok=True)
    print(f"\n[split] sheets used: {n_sheets}")
    sheets_out = []
    for k in range(n_sheets):
        parts = sheets.get(k, [])
        area_k = sum(p["area"] for p in parts)
        fill = area_k / sheet_area
        print(f"  sheet {k}: {len(parts):2d} parts, area {area_k:10.1f}, fill {fill * 100:5.2f}%")
        with open(os.path.join(args.out_dir, f"sheet_{k}.svg"), "w") as f:
            f.write(svg_for_sheet(parts, B, strip_height))
        sheets_out.append({
            "sheet": k,
            "fill": fill,
            "parts": [{"item_id": p["item_id"],
                       "rotation": p["rotation"],
                       "translation_local": p["translation_local"]} for p in parts],
        })

    with open(os.path.join(args.out_dir, "sheets.json"), "w") as f:
        json.dump(sheets_out, f, indent=2)

    overall = total_part_area / (n_sheets * sheet_area) if n_sheets else 0.0
    print(f"\n[split] total part area      : {total_part_area:.1f}")
    print(f"[split] sheet area (B*H)     : {sheet_area:.1f}")
    print(f"[split] overall utilisation  : {overall * 100:.2f}%  (total_part_area / (sheets * B * H))")
    print(f"[split] invariant extremes   : local_x in [{worst_local_min:.4f}, {worst_local_max:.4f}] "
          f"(allowed [0, {B}]); y in [{worst_y_min:.4f}, {worst_y_max:.4f}] "
          f"(allowed [0, {strip_height}])")
    if empty_lanes:
        print(f"[split] NOTE: empty lanes (no parts) at indices {empty_lanes}")
    print(f"[split] wrote {n_sheets} SVG(s) + sheets.json to {args.out_dir}/")
    print(f"[split] OK: all {len(placed)} parts satisfy the no-straddle invariant.")


if __name__ == "__main__":
    main()

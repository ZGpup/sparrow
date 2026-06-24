#!/usr/bin/env python3
"""Convert a LayerAndPeak order output folder into a sparrow/jagua-rs SPP instance.

Packs the walls, baseplate and contour pieces. Contour pieces carry interior holes
(`serialized[k].holes`), which are emitted as jagua-rs `type: polygon` shapes
(outer + inner rings) so the hole-packing feature can nest smaller pieces inside
larger pieces' voids. Hole-free shapes are emitted as `simple_polygon`.

The raw offset geometry contains self-intersections and micro-vertex clusters that
jagua-rs's `SPolygon::new` rejects, so each shape is repaired with shapely
(`make_valid` + light `simplify`) before export.

Run with a Python that has shapely, e.g. the `topo` / `layerandpeak-backend` conda env:
  ~/miniconda3/envs/layerandpeak-backend/bin/python \
      tools/layerandpeak_to_spp.py <order_output_dir>
"""
import argparse
import json
import os

import shapely
from shapely.geometry import GeometryCollection, MultiPolygon, Polygon
from shapely.validation import make_valid

ORIENTATIONS = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0]
# mm. Removes offset-noise micro-vertices and ~0.1mm spikes; shape-faithful at the
# 225mm piece scale (~0.1%), and well below the laser kerf.
SIMPLIFY_TOL = 0.25
# mm grid. jagua-rs uses f32 internally; snapping to this grid guarantees a minimum
# vertex spacing far above f32 precision (~1e-5 at coords ~150), so polygons valid
# in shapely's f64 stay valid (non-self-intersecting) after the f32 round-trip.
GRID = 0.02


def largest_polygon(geom):
    """Pick the largest Polygon out of a (possibly Multi/Collection) geometry."""
    if isinstance(geom, Polygon):
        return geom if not geom.is_empty else None
    if isinstance(geom, (MultiPolygon, GeometryCollection)):
        polys = [g for g in geom.geoms if isinstance(g, Polygon) and not g.is_empty]
        return max(polys, key=lambda p: p.area) if polys else None
    return None


def repair(exterior, holes):
    """Repair to a valid, simplified, f32-safe Polygon; return (outer, [inner...])."""
    poly = Polygon(exterior, [h for h in holes if len(h) >= 3])
    if not poly.is_valid:
        poly = largest_polygon(make_valid(poly))
        if poly is None:
            return None
    poly = largest_polygon(poly.simplify(SIMPLIFY_TOL, preserve_topology=True))
    if poly is None:
        return None
    # Snap to an f32-safe grid, then re-validate (snapping can introduce overlaps).
    poly = shapely.set_precision(poly, GRID)
    if not poly.is_valid:
        poly = largest_polygon(make_valid(poly))
    else:
        poly = largest_polygon(poly)
    if poly is None or poly.area <= 0:
        return None
    outer = [[float(x), float(y)] for x, y in poly.exterior.coords[:-1]]
    inner = [[[float(x), float(y)] for x, y in r.coords[:-1]] for r in poly.interiors]
    inner = [r for r in inner if len(r) >= 3]
    return outer, inner


def shape_for(exterior, holes):
    rep = repair(exterior, holes)
    if rep is None:
        return None
    outer, inner = rep
    if inner:
        return {"type": "polygon", "data": {"outer": outer, "inner": inner}}
    return {"type": "simple_polygon", "data": outer}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("order_dir")
    ap.add_argument("-o", "--out", default="data/input/mount_rainier.json")
    ap.add_argument("--name", default="mount_rainier")
    ap.add_argument("--strip-height", type=float, default=298.0)
    args = ap.parse_args()

    d = args.order_dir
    walls = json.load(open(os.path.join(d, "walls.json")))
    baseplate = json.load(open(os.path.join(d, "baseplate.json")))
    pieces = json.load(open(os.path.join(d, "pieces.json")))

    items = []
    skipped = 0

    def add(shape):
        if shape is None:
            return False
        items.append({
            "id": len(items), "demand": 1,
            "allowed_orientations": ORIENTATIONS, "shape": shape,
        })
        return True

    if not add(shape_for(baseplate["points"], [])):
        skipped += 1
    for w in walls:
        if not add(shape_for(w["points"], [])):
            skipped += 1
    for p in pieces:
        for sp in p["serialized"]:
            if not add(shape_for(sp["exterior"], sp.get("holes", []))):
                skipped += 1

    inst = {"name": args.name, "strip_height": args.strip_height, "items": items}
    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    with open(args.out, "w") as f:
        json.dump(inst, f)
    holey = sum(1 for it in items if it["shape"]["type"] == "polygon")
    holes = sum(len(it["shape"]["data"]["inner"]) for it in items
                if it["shape"]["type"] == "polygon")
    print(f"wrote {args.out}: {len(items)} items "
          f"({holey} with holes, {holes} holes total), skipped {skipped}, "
          f"strip_height={args.strip_height}")


if __name__ == "__main__":
    main()

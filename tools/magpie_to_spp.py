#!/usr/bin/env python3
"""Convert a magpie instance into a sparrow / jagua-rs strip-packing (SPP) instance.

magpie source format:
  { "name", "sheet": {"width", "height", "stock", "cost"},
    "allowed_orientations_deg": [..deg..],
    "pieces": [ { "id":<int>, "polygon":[[x,y],...], "payload":{...} }, ... ] }

sparrow SPP format (verified against data/input/swim.json):
  { "name", "strip_height":<float>, "items": [
      { "id":<int>, "demand":<int>,
        "allowed_orientations":[<deg float>,...],
        "shape": { "type":"simple_polygon", "data":[[x,y],...] } }, ... ] }

Mapping (the strip is FIXED in strip_height; sparrow minimizes the perpendicular width):
  - strip_height          = magpie sheet HEIGHT (perpendicular dim is minimized by sparrow)
  - item.id               = piece.id          (kept as-is; magpie ids are 0..N-1 consecutive)
  - item.demand           = 1                 (magpie packs one copy per piece)
  - item.allowed_orientations = top-level allowed_orientations_deg, as floats
  - item.shape            = simple_polygon over piece.polygon (used verbatim)
  - piece.payload         is dropped (sparrow has no metadata slot)

Usage:
  python3 tools/magpie_to_spp.py <magpie.json> <out.json> [--name NAME] [--strip-height H]
Defaults: name="lap_order", strip_height = magpie sheet["height"].
"""
import argparse
import json
import sys


def convert(magpie: dict, name: str | None, strip_height: float | None) -> dict:
    sheet = magpie["sheet"]
    if strip_height is None:
        strip_height = float(sheet["height"])
    if name is None:
        name = magpie.get("name", "instance")

    oris = [float(a) for a in magpie["allowed_orientations_deg"]]

    items = []
    for p in magpie["pieces"]:
        items.append({
            "id": int(p["id"]),
            "demand": 1,
            "allowed_orientations": oris,
            "shape": {
                "type": "simple_polygon",
                "data": p["polygon"],  # used verbatim (pre-cleaned for jagua-rs)
            },
        })

    return {"name": name, "strip_height": float(strip_height), "items": items}


def main(argv):
    ap = argparse.ArgumentParser(description="Convert magpie instance -> sparrow SPP instance")
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--name", default="lap_order")
    ap.add_argument("--strip-height", type=float, default=None)
    args = ap.parse_args(argv)

    with open(args.src) as f:
        magpie = json.load(f)

    spp = convert(magpie, args.name, args.strip_height)

    with open(args.dst, "w") as f:
        json.dump(spp, f)

    n = len(spp["items"])
    ids = [it["id"] for it in spp["items"]]
    consecutive = ids == list(range(n))
    print(f"wrote {args.dst}: name={spp['name']!r} strip_height={spp['strip_height']} "
          f"items={n} ids_consecutive_0..{n-1}={consecutive} "
          f"allowed_orientations={spp['items'][0]['allowed_orientations']}")


if __name__ == "__main__":
    main(sys.argv[1:])

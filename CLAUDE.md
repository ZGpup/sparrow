# CLAUDE.md — sparrow (bin-packing fork)

Guidance for working in this repository. This is a **fork** of [sparrow](https://github.com/JeroenGar/sparrow),
a strip-packing (SPP) nesting heuristic built on [jagua-rs](https://github.com/JeroenGar/jagua-rs).
This fork adds two features on top of upstream:
- **Bin-packing mode**: the single variable-width strip is partitioned into a row of fixed-width
  **sheets** by inserting immovable full-height "cut bars", so the same SPP optimizer packs parts
  into discrete sheets without any part straddling a sheet boundary.
- **Hole packing**: parts with interior voids (holes) are nested inside one another — a smaller part
  placed entirely within a larger part's hole is feasible, not a collision — raising density on
  hole-bearing instances. Implemented purely in geometry/import (the "keyhole/bridge" technique), with
  **no changes to the CDE, quadtree, surrogate, or sparrow's downstream proxies**.

> When touching jagua-rs APIs, **verify against the vendored source** under `vendor/jagua-rs/` — both
> sparrow and jagua-rs move fast and signatures drift between versions.

## What changed vs. upstream sparrow

### 1. Vendored jagua-rs (so it can be patched)
- `vendor/jagua-rs/` is a verbatim copy of crates.io **jagua-rs 0.7.2** (`.cargo_vcs_info.json` records
  the source), then patched (see below).
- `Cargo.toml` repoints the dependency from the crates.io version to the local path:
  ```toml
  #jagua-rs = { features = ["spp"], version = "0.7.2" }
  jagua-rs = { features = ["spp"], path = "vendor/jagua-rs" }
  ```
- To return to upstream jagua-rs, flip those two lines back.

### 2. Bin-packing mode — the cut bars (vendored jagua-rs)
`vendor/jagua-rs/src/probs/spp/entities/strip.rs`
- `Strip` gains two **`Copy`** fields: `bin_width: Option<f32>` and `bar_kerf: f32`
  (defaults `None` / `1.0`, set inside `Strip::new` **without** changing its signature so the SPP
  importer keeps compiling).
- `impl From<Strip> for Container` injects, when `bin_width == Some(B)`, full-height vertical bars at
  every sheet boundary as **one quality-0 `InferiorQualityZone`** (jagua-rs renders quality-0 zones as
  `HazardEntity::Hole`). Pitch `P = B + bar_kerf`; bar `i` spans `x ∈ [(i-1)P + B, (i-1)P + B + kerf]`,
  clamped to the strip width. `bin_width == None` ⇒ empty `quality_zones` ⇒ **plain SPP, byte-identical
  to upstream**.
- Bars persist across the optimizer's width-resize loop because the container is regenerated from
  `Strip` on every `set_width`, and the bar config lives on `Strip`.

`vendor/jagua-rs/src/io/svg/layout_to_svg.rs`
- Cosmetic: the collision-highlight match now draws a marker for `HazardEntity::Hole` (same as
  `Exterior`) instead of `warn!("unexpected hazard entity")`. Purely affects intermediate SVGs.

### 3. Bin-packing mode — teaching sparrow about holes (sparrow `src/`)
**Important:** a quality-0 zone does *not* "just work" in sparrow. Sparrow's own overlap machinery
`unimplemented!()`-panics on any hazard that isn't `PlacedItem`/`Exterior`. The bars only function
because we added a `Hole` arm in two hot paths. **All hole logic is gated by hole presence, so plain
SPP (no `--bin-width`) is unchanged** (verified: a plain run emits 0 quality zones, no panics).

- `src/quantify/mod.rs` — new `quantify_collision_poly_hole(part, hole_bbox)`. A bbox-penetration
  proxy mirroring `quantify_collision_poly_container` (which measures the part *outside* the
  container; this measures the part *inside* a forbidden hole). **It must not use a surrogate** —
  hole shapes are built via `convert_to_internal`, which does not generate one, so
  `quantify_collision_poly_poly` (surrogate-based) would panic. Exact feasibility is still decided by
  the CDE; this proxy only guides the GLS search and is positive whenever the CDE flags the overlap.
- `src/quantify/tracker.rs` — `Hole` arm in `recompute_loss_for_item`: accumulates hole-penetration
  into the per-item container-loss slot. The `Exterior` arm was changed from `=` to `+=` so it
  composes with holes (identical when no holes exist).
- `src/eval/specialized_jaguars_pipeline.rs` — `Hole` arm in `SpecializedHazardCollector::calc_weighted_loss`,
  weighted by the same container weight as `Exterior`.

### 4. CLI (sparrow `src/`)
- `src/util/io.rs` (`MainCli`) — new optional flags `--bin-width <f32>` and `--bar-kerf <f32>`.
- `src/main.rs` — after `import_instance`, if `--bin-width` is given, set `instance.base_strip.bin_width`
  (and `bar_kerf`) before constructing the problem. Everything downstream (resize loop, live SVG) then
  sees the bars for free.

### 6. Hole packing — nesting parts inside parts' voids (vendored jagua-rs + import)
**Goal:** a smaller part fully inside a larger part's interior hole = feasible; crossing the hole's
boundary or touching the solid ring = collision.

**Key insight (why this is cheap):** the entire CDE is driven by two `SPolygon` primitives — ray-casting
`collides_with(&Point)` and `edge_iter()`. Every place that bakes in "part-inside-part = collision"
routes through them: the containment test (`cd_engine.rs` `detect_containment_collision`, ray-casts the
candidate POI against the hazard ring), the quadtree presence classification (`qt_hazard.rs`,
`Interior if colliding => Entire, _ => None`), and POI/surrogate-pole generation (`pole.rs`, interior
test is `poly.collides_with(&centroid)`). So if a holed part's single ring is rebuilt as a
**bridge/keyhole ring** (each hole cut out to the boundary), all of these *automatically* treat the hole
interior as "outside the part" — a point in the void gets an even ray-crossing count. **No CDE,
quadtree, surrogate, or sparrow `src/` changes are needed** — the hole lives in the part geometry.

`vendor/jagua-rs/src/geometry/bridge.rs` (**new**)
- `bridge_holes(outer, holes) -> SPolygon` splices each hole into the outer ring through a thin **ε-slit**
  (`SLIT_RATIO = 1e-3` of the outer diameter). The slit **cannot be zero-width**: `SPolygon::new`
  rejects duplicate vertices, so the two corridor walls are offset *along the incident ring edges*
  (not perpendicular to the bridge — that tangles at sharp convex corners). The hole is traversed
  **clockwise** (reverse of its CCW order) so it subtracts area; holes are processed rightmost-first
  with a brute-force shortest-clear-bridge search + validate-and-retry against `SPolygon::new`.
- 5 unit tests, incl. a **CDE-level** test (register the bridged ring as an Interior-scope hazard;
  nested part is collision-free, straddling part collides) and an **R1 regression** (the bridged ring
  survives sparrow's item shape-modify pipeline without the hole being re-sealed).

`vendor/jagua-rs/src/io/import.rs`
- `import_item`'s `ExtShape::Polygon` arm now calls `bridge_holes(outer, inner)` when `inner` is
  non-empty (was: discard holes + `warn!`). **Empty `inner` ⇒ bare outer, byte-identical to upstream**;
  the `simple_polygon`/`rectangle` arms are untouched. `MultiPolygon` (disjoint bodies) still bails.

**Why no downstream changes (contrast with cut-bars):** a holed item is still a *single* `SPolygon`
registered as a `PlacedItem` — it creates **no new hazard entity**, so the surrogate, proxies, tracker,
separator and LBF all work unchanged. Item holes are **orthogonal to cut-bars** (container quality-0
`Hole` hazards) and compose with them.

**R1 gotcha — the shape-modify pipeline.** Sparrow runs every item through `simplify_shape(0.001)` +
`close_narrow_concavities((0.01, 0.01))` (no offset, since `min_item_separation = None`). An ε-slit
looks like a narrow concavity, but `close_narrow_concavities` only closes one whose cut-off **area is
< 1% of part area** (`shape_modification.rs:441`), and a slit's cut-off region is the *entire hole*. So
any hole big enough to nest a part (≫1% area) survives; sub-1%-area holes may get re-sealed (fine — too
small to host a part). The ε-slit itself is a hairline channel of "outside" into the solid; negligible,
and the CDE still catches real overlaps via the near-coincident slit edges.

### 5. Tooling (`tools/`) and data
- `tools/magpie_to_spp.py` — converts a magpie instance into a sparrow/jagua-rs SPP instance JSON.
- `tools/layerandpeak_to_spp.py` — converts a **LayerAndPeak** order-output folder (`walls.json` +
  `baseplate.json` + `pieces.json`) into a sparrow SPP instance, **preserving each contour piece's
  interior voids** (`serialized[k].holes`) as jagua-rs `type: polygon` (outer + `inner` rings) so hole
  packing can use them. Raw offset geometry has self-intersections and sub-mm "spike" artifacts that
  collapse under jagua-rs's **f32**, so each shape is repaired with shapely: `make_valid` →
  `simplify(0.25 mm)` → `set_precision(0.02 mm grid)`. **Run with a shapely-equipped Python**, e.g.
  `~/miniconda3/envs/layerandpeak-backend/bin/python` (or the `topo` env). Example:
  ```bash
  ~/miniconda3/envs/layerandpeak-backend/bin/python tools/layerandpeak_to_spp.py \
      "/Users/zgilmore/Projects/Personal/LayerAndPeak/backend/output/orders/<order>/<job>"
  # -> data/input/mount_rainier.json (61 items, 15 with holes; strip_height 298, 8-way orientations)
  ```
- `tools/split_sheets.py` — post-processes a bin-mode solution: reconstructs each placed part
  (rotation-then-translation, applied to the original input polygon), assigns it to a sheet
  (`lane = floor(min_x / P)`), **fails loudly if any part straddles a bar** or leaves its lane/height,
  and emits per-sheet SVGs + `output/sheets/sheets.json`, plus sheet count and utilisation.
- `tools/run_seeds.sh` — sweeps several RNG seeds and tabulates width/density per seed.
- `data/input/lap_order.json` — converted magpie instance: 82 hole-free parts, `strip_height = 298`.
  The magpie source at `/Users/zgilmore/Projects/Personal/magpie/data/lap_order.json` is **READ-ONLY**.
- `data/input/holes_synthetic.json` — hand-built hole-packing fixture: 4 frames with 30×60 voids + 4
  small parts that nest inside them. `holes_synthetic_solid.json` is the same parts with holes stripped
  (baseline for measuring the nesting gain).
- `data/input/mount_rainier.json` — real LayerAndPeak topo instance (61 parts, 15 with interior voids),
  produced by `layerandpeak_to_spp.py`.

## Build & run

```bash
source "$HOME/.cargo/env"
cargo build --release --features live_svg          # live_svg writes data/live/.live_solution.svg

# Plain strip pack (upstream behaviour):
./target/release/sparrow -i data/input/lap_order.json -t 1200 -s 0

# Bin mode (596-wide sheets, default 1.0 kerf):
./target/release/sparrow -i data/input/lap_order.json -t 1200 -s 0 --bin-width 596

# Slice the result into sheets and validate the no-straddle invariant:
tools/split_sheets.py --json output/final_lap_order.json --bin-width 596 --bar-kerf 1.0

# Hole packing — parts with `type: polygon` (outer + inner rings) nest into one another's voids.
# Hole logic only activates when an item actually has inner rings; this run is plain SPP otherwise.
./target/release/sparrow -i data/input/holes_synthetic.json -t 30 -s 0

# Hole packing + bin packing combined: nest into voids AND tile into 598×298 sheets.
# (strip_height 298 = sheet height; --bin-width 598 = sheet width.)
./target/release/sparrow -i data/input/mount_rainier.json -t 300 -s 0 --bin-width 598
tools/split_sheets.py --json output/final_mount_rainier.json --bin-width 598 --bar-kerf 1.0
```
Open `data/live/live_viewer.html` during a run to watch packing live; bars appear as grey vertical
bands at the sheet boundaries. `output/` and `**/.live_solution.svg` are git-ignored.

## Results on `lap_order` (82 parts, 596×298 sheets)
- **Bin mode, seed 0, t=1200:** 3 sheets, fills **67.7% / 37.8% / 9.1%**, overall utilisation **38.2%**,
  all 82 parts placed, **no straddles**. The last sheet holds only 9 small parts → reusable rectangular
  offcut.
- **Cost of the no-cross constraint** (same packer, min-width objective): strip density 0.584 → 0.522
  (≈ −11%); width to pack the same parts 1169.85 → 1310.79 (≈ +12%).
- **vs. magpie lbf (~0.38 utilisation):** roughly tied on the sheet axis (both ≈ 3 sheets), a large
  improvement over magpie's lbf in packing quality, achieved with the unmodified sparrow optimizer.

### Known caveat / gotcha
Sparrow minimises **strip width**, not **sheet count**. Its min-width solution can spill a few small
parts just past a bar into a near-empty trailing sheet while an earlier sheet is far from full. More
runtime improves density but did **not** reduce the sheet count (t=30 → t=1200: width 1657 → 1310, still
3 sheets). A genuinely sheet-count-optimal result would need a different objective — out of scope here,
since a hard rule of this fork is to leave sparrow's optimization algorithm unchanged.

## Results — hole packing
- **`holes_synthetic` (verified):** 4 frames (40×80, 30×60 void) + 4 small parts (26×56). With holes
  honored the strip packs to **width 160** (all 4 smalls nested in the voids, no straddle); with holes
  stripped to solid frames it needs **width 212** (≈ **−24.5%**). Density is *higher* for the solid case
  only because solid frames carry more material — **width is the meaningful metric** here.
- **`mount_rainier`:** real topo instance (61 parts, 15 holey). Plain strip pack at `t=300` reaches
  **width 1028.6 / 61.1% density** with no panics or geometry bails; holey contour pieces render with
  their voids cut out and smaller pieces nest inside.
- **`mount_rainier` bin mode** (`--bin-width 598`, `strip_height 298` → 598×298 sheets, `t=300`):
  hole packing **+** cut-bars together pack all 61 parts into **2 sheets** (sheet 0 fills **97.8%**,
  sheet 1 33.2%), **65.5% overall utilisation**, and `split_sheets.py` confirms **all 61 parts satisfy
  the no-straddle invariant** (no part crosses a cut-bar or leaves its sheet).

## Invariants to preserve when editing
- Plain SPP (`--bin-width` absent, no item holes) must stay byte-identical to upstream — keep all
  bar/hole logic gated. Item-hole logic only activates when `ExtShape::Polygon.inner` is non-empty.
- Keep `Strip` `Copy` (the resize loop relies on it).
- One `InferiorQualityZone` of quality 0 holding all bars (`Container::new` requires unique qualities).
- Never use a surrogate on a hole/zone shape built via `convert_to_internal` (none is generated).
- **Hole packing is geometry-only**: a holed item stays a single `SPolygon`/`PlacedItem` and creates no
  new hazard entity. Don't add `Hole`/zone logic to the item path — that's for cut-bars, and the two
  features are orthogonal. The ε-slit must stay non-zero (`SPolygon::new` rejects duplicate vertices).

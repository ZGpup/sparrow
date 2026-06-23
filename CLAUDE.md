# CLAUDE.md — sparrow (bin-packing fork)

Guidance for working in this repository. This is a **fork** of [sparrow](https://github.com/JeroenGar/sparrow),
a strip-packing (SPP) nesting heuristic built on [jagua-rs](https://github.com/JeroenGar/jagua-rs).
This fork adds a **bin-packing mode**: the single variable-width strip is partitioned into a row of
fixed-width **sheets** by inserting immovable full-height "cut bars", so the same SPP optimizer packs
parts into discrete sheets without any part straddling a sheet boundary.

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

### 5. Tooling (`tools/`) and data
- `tools/magpie_to_spp.py` — converts a magpie instance into a sparrow/jagua-rs SPP instance JSON.
- `tools/split_sheets.py` — post-processes a bin-mode solution: reconstructs each placed part
  (rotation-then-translation, applied to the original input polygon), assigns it to a sheet
  (`lane = floor(min_x / P)`), **fails loudly if any part straddles a bar** or leaves its lane/height,
  and emits per-sheet SVGs + `output/sheets/sheets.json`, plus sheet count and utilisation.
- `tools/run_seeds.sh` — sweeps several RNG seeds and tabulates width/density per seed.
- `data/input/lap_order.json` — converted magpie instance: 82 hole-free parts, `strip_height = 298`.
  The magpie source at `/Users/zgilmore/Projects/Personal/magpie/data/lap_order.json` is **READ-ONLY**.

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

## Invariants to preserve when editing
- Plain SPP (`--bin-width` absent) must stay byte-identical to upstream — keep all bar/hole logic gated.
- Keep `Strip` `Copy` (the resize loop relies on it).
- One `InferiorQualityZone` of quality 0 holding all bars (`Container::new` requires unique qualities).
- Never use a surrogate on a hole/zone shape built via `convert_to_internal` (none is generated).

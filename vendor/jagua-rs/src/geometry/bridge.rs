//! Merging a polygon-with-holes into a single [`SPolygon`] ring via the
//! "keyhole" / bridge technique.
//!
//! `SPolygon` is by definition a single closed ring with no holes, and the
//! entire collision-detection engine is driven by two of its primitives:
//! ray-casting [`SPolygon::collides_with`](crate::geometry::primitives::SPolygon)
//! and edge iteration. By splicing each hole into the outer boundary through a
//! thin ε-wide slit, the resulting single ring naturally reports any point in a
//! hole's interior as *outside* the part (even ray-crossing count), while a part
//! straddling a hole boundary still crosses the (now present) hole-ring edges.
//! This lets a smaller part nest fully inside a larger part's hole without any
//! change to the CDE, quadtree or surrogate machinery — the hole lives in the
//! part geometry.
//!
//! The slit cannot be zero-width: [`SPolygon::new`](crate::geometry::primitives::SPolygon)
//! rejects duplicate vertices, so the two corridor walls are offset by a small
//! ε perpendicular to the bridge.

use crate::geometry::geo_traits::CollidesWith;
use crate::geometry::primitives::{Edge, Point, SPolygon};
use anyhow::{Result, bail};

/// Width of a bridge slit as a fraction of the outer boundary's diameter.
///
/// Kept small so the slit is geometrically negligible, but large enough that the
/// corridor survives `f32` rounding (distinct vertices) and the item shape-modify
/// pipeline (`simplify_shape` / `close_narrow_concavities`). Both modify steps are
/// area-guarded, so a hole only survives if its area exceeds ~1% of the part area
/// — which holds for any hole large enough to nest a part inside.
const SLIT_RATIO: f32 = 1e-3;

/// Merges an outer boundary and its `holes` into a single simple-polygon ring by
/// bridging each hole to the boundary with a thin ε-slit (keyhole technique).
///
/// `outer` and each hole are expected to be valid [`SPolygon`]s (CCW, positive
/// area). The returned ring excludes every hole's interior from the part's
/// material. Returns an error if no collision-free bridge corridor can be found
/// for some hole (e.g. holes that overlap each other or the boundary).
pub fn bridge_holes(outer: &SPolygon, holes: &[SPolygon]) -> Result<SPolygon> {
    if holes.is_empty() {
        return Ok(outer.clone());
    }

    let eps = outer.diameter * SLIT_RATIO;

    // Process holes rightmost-first (descending bbox.x_max): a stable, deterministic
    // order that tends to keep each successive corridor short and unobstructed.
    let mut pending: Vec<&SPolygon> = holes.iter().collect();
    pending.sort_by(|a, b| {
        b.bbox
            .x_max
            .partial_cmp(&a.bbox.x_max)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut boundary = outer.clone();
    while let Some(hole) = pending.pop() {
        // `pending` now holds only the not-yet-merged holes the bridge must avoid.
        boundary = splice_hole(&boundary, hole, &pending, eps)?;
    }
    Ok(boundary)
}

/// Splices a single `hole` into the current `boundary` ring through an ε-slit and
/// returns the merged, validated ring.
fn splice_hole(
    boundary: &SPolygon,
    hole: &SPolygon,
    pending_holes: &[&SPolygon],
    eps: f32,
) -> Result<SPolygon> {
    let b_verts = &boundary.vertices;
    let h_verts = &hole.vertices;

    // Collect all collision-free bridges between a boundary vertex `bi` and a hole
    // vertex `hi`, ordered shortest-first. Brute force; cheap at item scale.
    let mut candidates: Vec<(usize, usize, f32)> = Vec::new();
    for (bi, &b) in b_verts.iter().enumerate() {
        for (hi, &h) in h_verts.iter().enumerate() {
            let seg = match Edge::try_new(b, h) {
                Ok(seg) => seg,
                Err(_) => continue, // coincident vertices: no corridor
            };
            let len = seg.length();
            if len <= eps {
                continue; // too short to carve a corridor
            }
            if bridge_is_clear(&seg, boundary, hole, pending_holes) {
                candidates.push((bi, hi, len));
            }
        }
    }
    candidates.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));

    // Build the ε-slit ring for each candidate (shortest first) and accept the first
    // that yields a valid simple polygon. The retry tolerates rare cases where the
    // offset corridor walls tangle for an awkward vertex pair.
    for (bi, hi, _) in candidates {
        let ring = build_ring(b_verts, h_verts, bi, hi, eps);
        if let Ok(sp) = SPolygon::new(ring) {
            return Ok(sp);
        }
    }
    bail!("could not find a collision-free bridge for a hole")
}

/// Builds the merged ring for a bridge between `boundary[bi]` and `hole[hi]`.
///
/// The slit walls are offset *along* the incident ring edges (not perpendicular to
/// the bridge) so the mouth points stay on the material side even at sharp convex
/// corners. The hole is traversed clockwise (reverse of its CCW order) so it
/// subtracts area.
fn build_ring(
    b_verts: &[Point],
    h_verts: &[Point],
    bi: usize,
    hi: usize,
    eps: f32,
) -> Vec<Point> {
    let n = b_verts.len();
    let m = h_verts.len();
    let b = b_verts[bi];
    let h = h_verts[hi];

    // A point offset from `from` toward `to`, by `eps` but never past 40% of the edge.
    let offset_along = |from: Point, to: Point| -> Point {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).sqrt();
        let d = eps.min(0.4 * len);
        Point(from.0 + dx * (d / len), from.1 + dy * (d / len))
    };

    let b_prev = b_verts[(bi + n - 1) % n];
    let b_next = b_verts[(bi + 1) % n];
    let h_prev = h_verts[(hi + m - 1) % m];
    let h_next = h_verts[(hi + 1) % m];

    // Mouth points on the boundary (toward predecessor / successor) and on the hole.
    let b_to_prev = offset_along(b, b_prev);
    let b_to_next = offset_along(b, b_next);
    let h_to_prev = offset_along(h, h_prev);
    let h_to_next = offset_along(h, h_next);

    // Replace boundary vertex `b` with: arrive from predecessor → b_to_prev → down
    // wall to h_to_prev → hole clockwise (h_prev, h_prev-1, … , h_next) → up wall
    // from h_to_next → b_to_next → continue to successor.
    let mut ring = Vec::with_capacity(n + m + 3);
    ring.extend_from_slice(&b_verts[..bi]);
    ring.push(b_to_prev);
    ring.push(h_to_prev);
    for step in 1..m {
        let idx = (hi + m - step) % m; // hi-1, hi-2, … : clockwise around the hole
        ring.push(h_verts[idx]);
    }
    ring.push(h_to_next);
    ring.push(b_to_next);
    ring.extend_from_slice(&b_verts[bi + 1..]);
    ring
}

/// Whether the candidate bridge `seg` stays inside the part's material: it must
/// cross no edge of the boundary or any not-yet-merged hole, and its midpoint must
/// lie in the material (inside the boundary ring, outside every pending hole).
fn bridge_is_clear(
    seg: &Edge,
    boundary: &SPolygon,
    hole: &SPolygon,
    pending_holes: &[&SPolygon],
) -> bool {
    // Retract the endpoints so the shared boundary/hole vertices don't count as
    // crossings (edge_intersection treats endpoints inclusively).
    let probe = seg.scale(0.9999);

    if boundary.edge_iter().any(|e| probe.collides_with(&e)) {
        return false;
    }
    if hole.edge_iter().any(|e| probe.collides_with(&e)) {
        return false;
    }
    for ph in pending_holes {
        if ph.edge_iter().any(|e| probe.collides_with(&e)) {
            return false;
        }
    }

    let mid = seg.centroid();
    if !boundary.collides_with(&mid) {
        return false; // midpoint outside the part
    }
    if hole.collides_with(&mid) {
        return false; // midpoint inside the hole we are bridging
    }
    for ph in pending_holes {
        if ph.collides_with(&mid) {
            return false; // midpoint inside another hole
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collision_detection::hazards::filter::NoFilter;
    use crate::collision_detection::hazards::{Hazard, HazardEntity};
    use crate::collision_detection::{CDEConfig, CDEngine};
    use crate::geometry::DTransformation;
    use crate::geometry::OriginalShape;
    use crate::geometry::fail_fast::SPSurrogateConfig;
    use crate::geometry::shape_modification::{ShapeModifyConfig, ShapeModifyMode};
    use std::sync::Arc;

    fn sp(points: &[(f32, f32)]) -> SPolygon {
        SPolygon::new(points.iter().map(|&(x, y)| Point(x, y)).collect()).unwrap()
    }

    #[test]
    fn square_with_square_hole() {
        let outer = sp(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        let hole = sp(&[(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]);

        let bridged = bridge_holes(&outer, &[hole]).unwrap();

        // Net area is outer (100) minus hole (16), give or take the tiny slit.
        assert!((bridged.area - 84.0).abs() < 0.1, "area was {}", bridged.area);

        // A point in the hole is *outside* the part; points in the solid annulus are
        // inside. Probe the mid-arm of each side (away from the corner-to-corner
        // bridge slit, which carves a negligible ε-wide sliver of "outside").
        assert!(!bridged.collides_with(&Point(5.0, 5.0)), "hole centre should be outside");
        assert!(bridged.collides_with(&Point(5.0, 1.5)), "below-hole solid should be inside");
        assert!(bridged.collides_with(&Point(5.0, 8.5)), "above-hole solid should be inside");
        assert!(bridged.collides_with(&Point(1.5, 5.0)), "left-of-hole solid should be inside");
        assert!(bridged.collides_with(&Point(8.5, 5.0)), "right-of-hole solid should be inside");
    }

    /// Gating invariant: a hole-free part is left byte-identical, so plain SPP is
    /// unaffected (the importer never even calls `bridge_holes` for empty `inner`,
    /// but this pins the behaviour).
    #[test]
    fn no_holes_is_identity() {
        let outer = sp(&[(0.0, 0.0), (10.0, 0.0), (10.0, 6.0), (0.0, 6.0)]);
        let bridged = bridge_holes(&outer, &[]).unwrap();
        assert_eq!(bridged.vertices, outer.vertices);
        assert_eq!(bridged.area, outer.area);
    }

    #[test]
    fn multiple_holes() {
        let outer = sp(&[(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)]);
        let hole_a = sp(&[(2.0, 3.0), (6.0, 3.0), (6.0, 7.0), (2.0, 7.0)]);
        let hole_b = sp(&[(12.0, 3.0), (16.0, 3.0), (16.0, 7.0), (12.0, 7.0)]);

        let bridged = bridge_holes(&outer, &[hole_a, hole_b]).unwrap();

        // 200 - 16 - 16 = 168, minus two negligible ε-slit slivers.
        assert!((bridged.area - 168.0).abs() < 0.5, "area was {}", bridged.area);
        assert!(!bridged.collides_with(&Point(4.0, 5.0)), "hole A centre outside");
        assert!(!bridged.collides_with(&Point(14.0, 5.0)), "hole B centre outside");
        assert!(bridged.collides_with(&Point(9.0, 5.0)), "between holes is solid");
    }

    /// The authoritative CDE must treat a part fully inside the void as
    /// collision-free, and a part straddling the void boundary as colliding.
    #[test]
    fn cde_allows_nesting_rejects_straddle() {
        let outer = sp(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        let hole = sp(&[(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]);
        let bridged = bridge_holes(&outer, &[hole]).unwrap();

        let config = CDEConfig {
            quadtree_depth: 4,
            cd_threshold: 16,
            item_surrogate_config: SPSurrogateConfig {
                n_pole_limits: [(64, 0.0), (16, 0.8), (8, 0.9)],
                n_ff_poles: 1,
                n_ff_piers: 0,
            },
        };
        // A `Hole` hazard has Interior scope, identical CDE containment semantics to
        // a placed item — a faithful, simpler proxy for "part as obstacle". The CDE
        // also requires an Exterior hazard (the surrounding container boundary).
        let container = sp(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        let hazards = vec![
            Hazard::new(HazardEntity::Exterior, Arc::new(container), false),
            Hazard::new(HazardEntity::Hole { idx: 0 }, Arc::new(bridged.clone()), false),
        ];
        let cde = CDEngine::new(bridged.bbox.inflate_to_square(), hazards, config);

        // 2x2 part fully inside the 4x4 void: collision-free.
        let nested = sp(&[(4.0, 4.0), (6.0, 4.0), (6.0, 6.0), (4.0, 6.0)]);
        assert!(
            !cde.detect_poly_collision(&nested, &NoFilter),
            "part nested fully inside the void should be collision-free"
        );

        // Part crossing the void boundary (and the surrounding solid): collides.
        let straddle = sp(&[(5.0, 5.0), (9.0, 5.0), (9.0, 9.0), (5.0, 9.0)]);
        assert!(
            cde.detect_poly_collision(&straddle, &NoFilter),
            "part straddling the void boundary should collide"
        );
    }

    /// R1 regression: the bridged ring must survive sparrow's item shape-modify
    /// pipeline (`simplify_shape` + `close_narrow_concavities`) without the slit
    /// being closed and the hole re-sealed.
    #[test]
    fn hole_survives_shape_modify_pipeline() {
        let outer = sp(&[(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)]);
        let hole = sp(&[(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)]);
        let bridged = bridge_holes(&outer, &[hole]).unwrap();

        let orig = OriginalShape {
            shape: bridged,
            pre_transform: DTransformation::empty(),
            modify_mode: ShapeModifyMode::Inflate,
            modify_config: ShapeModifyConfig {
                // Mirrors sparrow's DEFAULT_SPARROW_CONFIG for items.
                simplify_tolerance: Some(0.001),
                offset: None,
                narrow_concavity_cutoff: Some((0.01, 0.01)),
            },
        };
        let modified = orig.convert_to_internal().unwrap();

        assert!(
            (modified.area - 84.0).abs() < 1.0,
            "hole sealed by modify pipeline: area was {}",
            modified.area
        );
        assert!(
            !modified.collides_with(&Point(5.0, 5.0)),
            "hole centre should remain outside after shape-modify"
        );
    }
}

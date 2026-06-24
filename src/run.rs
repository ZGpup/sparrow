//! Headless entry point for embedding sparrow as a library (e.g. from a Python binding).
//!
//! [`solve`] runs the full optimizer on an already-imported [`SPInstance`] with no SVG export,
//! no Ctrl-C handler, and no logging side effects — just a seed and time budgets in, a
//! [`SPSolution`] out. The CLI (`src/main.rs`) keeps its own wiring (live SVG, Ctrl-C); this is
//! the minimal path used by downstream crates that only want the result.

use std::time::Duration;

use rand::SeedableRng;
use rand::rngs::Xoshiro256PlusPlus;

use jagua_rs::probs::spp::entities::{SPInstance, SPSolution};

use crate::config::DEFAULT_SPARROW_CONFIG;
use crate::optimizer::optimize;
use crate::util::listener::DummySolListener;
use crate::util::terminator::BasicTerminator;

/// Run the optimizer headlessly and return the final solution.
///
/// `instance` is the fully-built problem (set `instance.base_strip.bin_width` / `bar_kerf`
/// beforehand for bin-packing mode). `seed` makes the run reproducible. `explore` / `compress`
/// are the time budgets for the two optimization phases; everything else uses
/// [`DEFAULT_SPARROW_CONFIG`].
pub fn solve(
    instance: SPInstance,
    seed: u64,
    explore: Duration,
    compress: Duration,
) -> SPSolution {
    let mut config = DEFAULT_SPARROW_CONFIG;
    config.expl_cfg.time_limit = explore;
    config.cmpr_cfg.time_limit = compress;

    let rng = Xoshiro256PlusPlus::seed_from_u64(seed);

    // No-op listener (no SVG/intermediate export) and a plain time-budget terminator. `optimize`
    // calls `new_timeout` itself at the start of each phase, so the terminator starts empty.
    let mut listener = DummySolListener;
    let mut terminator = BasicTerminator::new();

    optimize(
        instance,
        rng,
        &mut listener,
        &mut terminator,
        &config.expl_cfg,
        &config.cmpr_cfg,
        None,
    )
}

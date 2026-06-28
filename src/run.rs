//! Headless entry point for embedding sparrow as a library (e.g. from a Python binding).
//!
//! [`solve`] runs the full optimizer on an already-imported [`SPInstance`] with no SVG export,
//! no Ctrl-C handler, and no logging side effects — just a seed and time budgets in, a
//! [`SPSolution`] out. [`solve_live`] is the same but additionally streams the current best
//! solution to an SVG file for live viewing. The CLI (`src/main.rs`) keeps its own wiring
//! (final/intermediate SVGs, Ctrl-C); this is the minimal path used by downstream crates.

use std::time::Duration;

use rand::SeedableRng;
use rand::rngs::Xoshiro256PlusPlus;

use jagua_rs::probs::spp::entities::{SPInstance, SPSolution};

use crate::config::DEFAULT_SPARROW_CONFIG;
use crate::optimizer::optimize;
use crate::util::listener::DummySolListener;
use crate::util::svg_exporter::SvgExporter;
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
    solve_live(instance, seed, explore, compress, None)
}

/// Like [`solve`], but when `live_svg_path` is `Some`, writes a continuously-updated SVG of the
/// current best solution to that path while optimizing — open the bundled `live_viewer.html`
/// next to it in a browser to watch packing progress. The parent directory must already exist
/// (the writer does not create it). `None` reproduces the headless behaviour of [`solve`].
pub fn solve_live(
    instance: SPInstance,
    seed: u64,
    explore: Duration,
    compress: Duration,
    live_svg_path: Option<String>,
) -> SPSolution {
    let mut config = DEFAULT_SPARROW_CONFIG;
    config.expl_cfg.time_limit = explore;
    config.cmpr_cfg.time_limit = compress;

    let rng = Xoshiro256PlusPlus::seed_from_u64(seed);

    // `optimize` calls `new_timeout` itself at the start of each phase, so the terminator starts empty.
    let mut terminator = BasicTerminator::new();

    // A live path swaps the no-op listener for sparrow's SvgExporter (final + intermediate disabled,
    // live only). Both impl SolutionListener; branching keeps `optimize` monomorphic per arm.
    match live_svg_path {
        Some(path) => {
            let mut listener = SvgExporter::new(None, None, Some(path));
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
        None => {
            let mut listener = DummySolListener;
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
    }
}

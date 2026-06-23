use crate::collision_detection::CDEConfig;
use crate::entities::{Container, InferiorQualityZone};
use crate::geometry::primitives::{Rect, SPolygon};
use crate::geometry::shape_modification::{ShapeModifyConfig, ShapeModifyMode};
use crate::geometry::{DTransformation, OriginalShape};
use anyhow::{Result, ensure};

#[derive(Clone, Debug, Copy, PartialEq)]
/// Represents a rectangular container with fixed height and variable width.
pub struct Strip {
    pub fixed_height: f32,
    pub cde_config: CDEConfig,
    pub shape_modify_config: ShapeModifyConfig,
    pub width: f32,
    /// When `Some(B)`, the strip is partitioned into fixed-width "bins" (sheets) of width `B`
    /// by inserting immovable full-height vertical bars (quality-0 holes) at every bin boundary.
    /// This turns the strip-packing optimizer into a bin-packer where no item may straddle a
    /// boundary. `None` (the default) leaves the strip unconstrained (plain SPP behaviour).
    pub bin_width: Option<f32>,
    /// Width of each inserted bar (the saw kerf / sheet separation). Only used when `bin_width`
    /// is `Some`. The repeating pitch is `bin_width + bar_kerf`.
    pub bar_kerf: f32,
}

impl Strip {
    pub fn new(
        fixed_height: f32,
        cde_config: CDEConfig,
        shape_modify_config: ShapeModifyConfig,
        width: f32,
    ) -> Result<Self> {
        ensure!(fixed_height > 0.0, "strip height must be positive");
        ensure!(width > 0.0, "strip width must be positive");
        Ok(Strip {
            fixed_height,
            cde_config,
            shape_modify_config,
            width,
            bin_width: None,
            bar_kerf: 1.0,
        })
    }

    pub fn set_width(&mut self, width: f32) {
        assert!(width > 0.0, "strip width must be positive");
        self.width = width;
    }
}

impl From<Strip> for Container {
    fn from(s: Strip) -> Container {
        let id = s.width.to_bits() as usize;

        // In bin mode, build full-height vertical bars at every sheet boundary and pass them as a
        // single quality-0 zone (a set of holes the optimizer must avoid). Empty otherwise so plain
        // SPP behaves exactly as before.
        let quality_zones = match s.bin_width {
            None => vec![],
            Some(bin_width) => {
                let pitch = bin_width + s.bar_kerf;
                let mut bars: Vec<OriginalShape> = vec![];
                // Bar `i` (i = 1, 2, ...) occupies x in
                // [(i-1)*pitch + bin_width, (i-1)*pitch + bin_width + bar_kerf].
                // Generate while the bar's left edge is inside the strip; clamp the right edge to
                // the strip width and drop any sliver bar that survives only as a clamped remnant.
                let mut i = 1usize;
                loop {
                    let x0 = (i as f32 - 1.0) * pitch + bin_width;
                    if x0 >= s.width {
                        break;
                    }
                    let x1 = (x0 + s.bar_kerf).min(s.width);
                    i += 1;
                    if x1 - x0 <= 1e-3 {
                        continue;
                    }
                    let rect = Rect::try_new(x0, 0.0, x1, s.fixed_height)
                        .expect("bar rect should be valid");
                    bars.push(OriginalShape {
                        shape: SPolygon::from(rect),
                        pre_transform: DTransformation::empty(),
                        // Inflate so an explicit positive `offset` enlarges the no-go zone, mirroring
                        // the base container importer's zone construction. With `offset: None` (the
                        // sparrow default) this is a no-op and the bar keeps its exact kerf width.
                        modify_mode: ShapeModifyMode::Inflate,
                        modify_config: s.shape_modify_config,
                    });
                }
                vec![InferiorQualityZone::new(0, bars).expect("bar quality zone should be valid")]
            }
        };

        Container::new(
            id,
            OriginalShape {
                shape: SPolygon::from(Rect::try_new(0.0, 0.0, s.width, s.fixed_height).unwrap()),
                pre_transform: DTransformation::empty(),
                modify_mode: ShapeModifyMode::Deflate,
                modify_config: s.shape_modify_config,
            },
            quality_zones,
            s.cde_config,
        )
        .unwrap()
    }
}

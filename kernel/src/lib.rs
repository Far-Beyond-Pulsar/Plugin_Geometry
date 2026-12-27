//! Level geometry: solid shapes whose faces are polygons that may have holes.
//!
//! Every edit is a value ([`Operation`], or an [`Opening`] across several
//! shapes) applied to a copy of the shape. The result is validated, and an
//! edit that would give a shape that cannot be built or edited afterwards is
//! refused with a reason, leaving the input as it was.
//!
//! Positions are local to the object that holds the shape, in metres, Y up.

mod error;
mod lightmap;
mod mesh;
mod opening;
mod ops;
mod polygon;
mod save;
mod primitives;
mod shape;
mod surface;
mod topology;
mod validate;

pub use error::{Reason, Refusal};
pub use lightmap::{Packing, pack};
pub use mesh::{CollisionMesh, RenderMesh, Section};
pub use opening::{Opening, Placement, cut_opening};
pub use ops::{Applied, Notice, Operation, apply};
pub use save::{LoadError, MAX_SAVED_BYTES, SaveError};
pub use shape::{Alignment, Face, FaceId, Fitted, MAX_FACES, Shape, VertexId};
pub use topology::{edge_loop, edge_ring, flat_group, grow, is_convex};
pub use primitives::{Primitive, extrude_profile, steps_for, sweep};
pub use surface::{
    Atlas, Hotspot, Repeat, align_to_world, face_bounds, fit, follow, justify, nudge, rotate_uv,
    scale_uv, wrap,
};
pub use validate::Warning;

/// Distances below this (0.1 mm) count as touching. 32-bit positions are
/// finer than this within a kilometre of the object's origin.
pub const TOLERANCE: f64 = 1e-4;

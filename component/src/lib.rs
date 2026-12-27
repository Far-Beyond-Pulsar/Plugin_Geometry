//! Level geometry (`pulsar.geometry`): the component that holds a level shape.
//!
//! [`GeometryComponent`] saves the shape as one text value. The mesh that is
//! drawn and collided with is built from it in a **generated part**: a child
//! object carrying a `StaticMeshComponent` (and, when the shape collides, a
//! `ColliderComponent`), replaced whenever the shape changes and never saved
//! on its own (`pulsar_scene_model::level_instances::InternalPart`).
//!
//! This crate registers nothing itself but its type's script methods: the
//! plugin's root crate (`geometry_plugin`) submits the component class.

mod component;
mod mesh;
mod part;

pub use component::*;
pub use mesh::{BuiltMesh, build_mesh, without_faces};
pub use part::{floor_of, part_of, rebuild, set_section, show_mesh};

/// The class name scripts and level files use.
pub const GEOMETRY_CLASS_NAME: &str = "GeometryComponent";

/// The farthest any corner of the saved shape is from its object's origin:
/// how far away the object must be before it may leave the world.
pub fn streaming_reach(component: &dyn std::any::Any) -> Option<f32> {
    let component = component.downcast_ref::<GeometryComponent>()?;
    let shape = component.load_shape().ok()??;
    Some(
        shape
            .vertices()
            .values()
            .map(|p| glam::Vec3::from_array(*p).length())
            .fold(0.0, f32::max),
    )
}

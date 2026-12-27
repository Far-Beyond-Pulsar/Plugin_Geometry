//! The component itself: the saved values and what reads them.

use engine_class_derive::{engine_class, world_component};
use geometry_api::{MaterialEntry, format_materials, parse_materials};
use geometry_kernel::{LoadError, Primitive, Shape};
use pulsar_reflection::Reflectable;
use serde::{Deserialize, Serialize};

/// What a shape does in the physics world.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Reflectable, Default)]
pub enum GeometryCollision {
    /// Blocks everything; the shape is drawn.
    #[default]
    Solid,
    /// Blocks on the `PlayerOnly` collision layer; drawn in the editor only.
    PlayerOnly,
    /// Reports what overlaps it; drawn in the editor only.
    Trigger,
    /// No collider; the shape is drawn.
    None,
}

impl GeometryCollision {
    /// Whether the game draws the shape.
    pub fn drawn_in_game(self) -> bool {
        matches!(self, Self::Solid | Self::None)
    }
}

#[engine_class(category = "Geometry", clone, debug, serialize, deserialize)]
#[category("Geometry", category_color = "#7BAF6A")]
#[category("Physics", category_color = "#4ECDC4")]
#[serde(default)]
pub struct GeometryComponent {
    /// The shape, as one versioned text value (`geometry:1:...`). One value
    /// cannot be merged half from one person's edit and half from another's.
    #[property(category = "Geometry")]
    pub geometry: String,
    /// The numbers the shape was made from, as long as no corner, edge or
    /// face has been edited by hand (empty after that).
    #[property(category = "Geometry")]
    pub shape: String,
    /// The material slots faces use: material and size in metres.
    #[property(category = "Geometry")]
    pub materials: String,
    /// Edges bent by less than this many degrees are shaded smooth, unless
    /// marked hard or soft.
    #[property(min = 0.0, max = 180.0, step = 1.0, category = "Geometry")]
    pub smoothing_angle: f32,
    #[property(category = "Physics")]
    pub collision: GeometryCollision,
    /// Collides as the shape's convex hull rather than its triangles. A body
    /// with free physics needs it.
    #[property(category = "Physics")]
    pub convex: bool,
    /// The `.physmat` it is made of; empty: engine defaults.
    #[property(category = "Physics")]
    pub physics_material: String,
    /// A layer of the project's collision layers.
    #[property(category = "Physics")]
    pub layer: String,
}

impl Default for GeometryComponent {
    fn default() -> Self {
        Self {
            geometry: String::new(),
            shape: String::new(),
            materials: String::new(),
            smoothing_angle: 40.0,
            collision: GeometryCollision::Solid,
            convex: false,
            physics_material: String::new(),
            layer: "Default".into(),
        }
    }
}

impl GeometryComponent {
    /// A component holding a primitive, its numbers kept.
    pub fn from_primitive(primitive: &Primitive) -> Result<Self, String> {
        let shape = primitive.build().map_err(|r| r.to_string())?;
        Ok(Self {
            geometry: shape.save().map_err(|e| e.to_string())?,
            shape: serde_json::to_string(primitive).unwrap_or_default(),
            ..Self::default()
        })
    }

    /// The saved shape; `None` when the component holds none yet.
    pub fn load_shape(&self) -> Result<Option<Shape>, LoadError> {
        if self.geometry.is_empty() {
            return Ok(None);
        }
        Shape::load(&self.geometry).map(Some)
    }

    /// The numbers the shape was made from, if it has not been edited by hand.
    pub fn primitive(&self) -> Option<Primitive> {
        serde_json::from_str(&self.shape).ok()
    }

    pub fn material_entries(&self) -> Vec<MaterialEntry> {
        parse_materials(&self.materials)
    }

    pub fn set_material_entries(&mut self, entries: &[MaterialEntry]) {
        self.materials = format_materials(entries);
    }
}

/// The saved shape of the component on `entity`.
fn shape_on(
    world: &pulsar_scenedb::World,
    entity: pulsar_scenedb::Entity,
) -> Result<Shape, String> {
    world
        .get::<GeometryComponent>(entity)
        .ok_or("the object has no geometry")?
        .load_shape()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "the geometry has no shape".to_string())
}

#[world_component]
impl GeometryComponent {}

// A game reads a shape; changing one while it runs is not offered. Each call
// unpacks the saved shape, so read once and keep the answer.
#[pulsar_scenedb::component_methods]
impl GeometryComponent {
    /// How many faces the shape has.
    #[world_method(category = "Geometry")]
    pub fn face_count(
        world: &mut pulsar_scenedb::World,
        entity: pulsar_scenedb::Entity,
    ) -> Result<i32, String> {
        Ok(shape_on(world, entity)?.faces().len() as i32)
    }

    /// The width, height and depth of the box around the shape, in metres, in
    /// the object's own space.
    #[world_method(category = "Geometry")]
    pub fn shape_size(
        world: &mut pulsar_scenedb::World,
        entity: pulsar_scenedb::Entity,
    ) -> Result<[f32; 3], String> {
        let shape = shape_on(world, entity)?;
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in shape.vertices().values() {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        Ok(std::array::from_fn(|i| (hi[i] - lo[i]).max(0.0)))
    }

    /// Whether the shape is closed, with no missing face.
    #[world_method(category = "Geometry")]
    pub fn is_solid(
        world: &mut pulsar_scenedb::World,
        entity: pulsar_scenedb::Entity,
    ) -> Result<bool, String> {
        Ok(shape_on(world, entity)?.is_closed())
    }

    /// The volume of a closed shape in cubic metres; zero for an open one.
    #[world_method(category = "Geometry")]
    pub fn solid_volume(
        world: &mut pulsar_scenedb::World,
        entity: pulsar_scenedb::Entity,
    ) -> Result<f32, String> {
        let shape = shape_on(world, entity)?;
        Ok(if shape.is_closed() {
            shape.volume().abs() as f32
        } else {
            0.0
        })
    }
}

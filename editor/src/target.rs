//! Reading and writing the level's geometry objects. Every edit goes through
//! the editor's undoable commands.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, OnceLock};

use geometry_api::MaterialEntry;
use geometry_component::{GEOMETRY_CLASS_NAME, GeometryCollision, GeometryComponent, part_of};
use geometry_kernel::{
    FaceId, Opening, Operation, Placement, Primitive, Refusal, SaveError, Shape, Warning, apply,
    cut_opening,
};
use glam::{DMat3, DMat4, DVec3};
use parking_lot::Mutex;
use physics_api::body::{BodyType, RigidBody};
use pulsar_scene_model::hierarchy_transform::world_matrix_of;
use pulsar_scene_model::world_ext::SceneWorldExt;
use pulsar_scenedb::{Entity, World};
use ui_level_editor::commands::{ComponentData, SceneCommand, TypedComponent, execute_command};
use ui_level_editor::extend::add_object;
use ui_level_editor::scene_edit::{ObjectType, Transform, components::get_components, objects};
use ui_level_editor::{LevelEditorState, commands::CommandResult};

use crate::state::GeometryStateExt as _;

/// A geometry object of the level, read at one moment.
#[derive(Clone)]
pub struct Target {
    pub id: String,
    pub instance: Entity,
    /// The object the component is on.
    pub owner: Entity,
    pub component: GeometryComponent,
    pub shape: Arc<Shape>,
    loaded: Arc<Loaded>,
    /// While the cut-away view is on: the local height above which the
    /// shape is not drawn, and so not picked.
    pub section: Option<f32>,
    /// The walls the cut-away view leaves out, and so not picked.
    pub hidden: Arc<std::collections::BTreeSet<FaceId>>,
    /// Local to world.
    pub matrix: DMat4,
    pub locked: bool,
}

impl Target {
    pub fn world_point(&self, local: [f32; 3]) -> DVec3 {
        self.matrix
            .transform_point3(glam::Vec3::from_array(local).as_dvec3())
    }

    pub fn local_point(&self, world: DVec3) -> DVec3 {
        self.matrix.inverse().transform_point3(world)
    }

    /// A world direction and length in the object's space.
    pub fn local_vector(&self, world: DVec3) -> [f32; 3] {
        let v = self.matrix.inverse().transform_vector3(world);
        [v.x as f32, v.y as f32, v.z as f32]
    }

    /// Whether a point of the object's space is cut away from the view.
    pub fn cut_off(&self, local_y: f64) -> bool {
        self.section.is_some_and(|top| local_y > top as f64 + 1e-4)
    }

    /// What looks wrong with the shape, worked out once for each saved value.
    pub fn warnings(&self) -> &[Warning] {
        self.loaded.warnings.get_or_init(|| self.shape.warnings())
    }

    /// How full the shape is, of its face limit and its saved size limit.
    pub fn fullness(&self) -> f32 {
        let faces = self.shape.faces().len() as f32 / geometry_kernel::MAX_FACES as f32;
        let bytes = self.component.geometry.len() as f32 / geometry_kernel::MAX_SAVED_BYTES as f32;
        faces.max(bytes)
    }

    /// How large a metre of the shape is in the level, along its axes: other
    /// than one under a scaled parent.
    pub fn world_scale(&self) -> [f64; 3] {
        [self.matrix.x_axis, self.matrix.y_axis, self.matrix.z_axis]
            .map(|axis| axis.truncate().length())
    }

    pub fn is_scaled(&self) -> bool {
        self.world_scale().iter().any(|s| (s - 1.0).abs() > 1e-4)
    }

    /// Whether free physics moves the object while its collision follows the
    /// shape's triangles, which a moving body cannot use.
    pub fn needs_convex(&self, world: &World) -> bool {
        if self.component.convex || self.component.collision == GeometryCollision::None {
            return false;
        }
        RigidBody::resolve()
            .and_then(|class| {
                let on = class.on(world, self.owner)?;
                Some(
                    *class.enabled.get(world, on)?
                        && *class.body_type.get(world, on)? == BodyType::Dynamic,
                )
            })
            .unwrap_or(false)
    }

    pub fn materials(&self) -> Vec<MaterialEntry> {
        self.component.material_entries()
    }

    /// The generated part, to preview a drag on.
    pub fn part(&self, world: &World) -> Option<Entity> {
        part_of(world, self.instance)
    }
}

/// A saved shape once unpacked.
struct Loaded {
    shape: Arc<Shape>,
    warnings: OnceLock<Vec<Warning>>,
}

/// Loaded shapes by their saved text: the overlay reads the selection every
/// frame and a drawing tool reads the whole level on every pointer move, and
/// unpacking each time would not be free. Bounded by the saved text it holds,
/// not by a count, so a level of many small shapes does not thrash.
fn loaded(component: &GeometryComponent) -> Option<Arc<Loaded>> {
    use std::hash::{Hash as _, Hasher as _};
    static CACHE: LazyLock<Mutex<(HashMap<u64, Arc<Loaded>>, usize)>> =
        LazyLock::new(Mutex::default);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    component.geometry.hash(&mut hasher);
    let key = hasher.finish();
    if let Some(found) = CACHE.lock().0.get(&key) {
        return Some(found.clone());
    }
    let entry = Arc::new(Loaded {
        shape: Arc::new(component.load_shape().ok()??),
        warnings: OnceLock::new(),
    });
    let mut cache = CACHE.lock();
    if cache.1 > CACHED_TEXT_BYTES {
        cache.0.clear();
        cache.1 = 0;
    }
    cache.1 += component.geometry.len();
    cache.0.insert(key, entry.clone());
    Some(entry)
}

/// How much saved text the loaded shapes stand for before the cache empties.
const CACHED_TEXT_BYTES: usize = 32 * 1024 * 1024;

fn read(
    world: &World,
    owner: Entity,
    instance: Entity,
    component: &GeometryComponent,
    cut: Option<f32>,
) -> Option<Target> {
    let id = world.stable_id_of(owner)?.to_string();
    let loaded = loaded(component)?;
    let shape = loaded.shape.clone();
    let section = cut.and_then(|above| geometry_component::floor_of(&shape).map(|y| y + above));
    Some(Target {
        id,
        instance,
        owner,
        component: component.clone(),
        shape,
        loaded,
        section,
        hidden: Arc::default(),
        matrix: world_matrix_of(world, owner)?,
        locked: world
            .get::<pulsar_scene_model::Visibility>(owner)
            .is_some_and(|v| v.locked),
    })
}

/// Every geometry object shown in the level, by id.
pub fn all(state: &LevelEditorState) -> Vec<Target> {
    let cut = state.geometry().cut_height();
    let world = state.scene.world();
    let mut list: Vec<Target> = pulsar_scene_model::attachments::enabled_components::<
        GeometryComponent,
    >(&world)
    .filter(|(_, owner, _)| world.is_shown(*owner))
    .filter_map(|(instance, owner, component)| read(&world, owner, instance, component, cut))
    .collect();
    hide(&mut list, state);
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

pub fn find(state: &LevelEditorState, id: &str) -> Option<Target> {
    let cut = state.geometry().cut_height();
    let world = state.scene.world();
    let owner = world.entity_for(id)?;
    pulsar_scene_model::attachments::enabled_components::<GeometryComponent>(&world)
        .find(|(_, o, _)| *o == owner)
        .and_then(|(instance, owner, component)| read(&world, owner, instance, component, cut))
}

fn hide(list: &mut [Target], state: &LevelEditorState) {
    let walls = state.geometry().walls;
    for target in list {
        if let Some(hidden) = walls.get(&target.instance) {
            target.hidden = hidden.clone();
        }
    }
}

/// Whether the object is a sublevel's content, which only that level's own file
/// changes.
pub fn in_sublevel(state: &LevelEditorState, target: &Target) -> bool {
    engine_backend::scene::level_instances::is_member(&state.scene.world(), target.owner)
}

/// Whether an object stands under `id` that is not named in `among`.
pub fn has_others_under(state: &LevelEditorState, id: &str, among: &[String]) -> bool {
    let world = state.scene.world();
    objects::get_object(&world, id).is_some_and(|object| {
        object.children.iter().any(|child| {
            !among.contains(child)
                && world.entity_for(child).is_some_and(|it| {
                    world
                        .get::<engine_backend::scene::level_instances::InternalPart>(it)
                        .is_none()
                })
        })
    })
}

/// Whether the object holds a geometry component.
pub fn is_geometry(world: &World, entity: Entity) -> bool {
    pulsar_scene_model::attachments::enabled_components::<GeometryComponent>(world)
        .any(|(_, owner, _)| owner == entity)
}

/// The selected geometry objects.
pub fn selected(state: &LevelEditorState) -> Vec<Target> {
    named(state, &state.scene.selected_objects())
}

/// The geometry objects among `ids`, in that order.
pub fn named(state: &LevelEditorState, ids: &[String]) -> Vec<Target> {
    if ids.is_empty() {
        return Vec::new();
    }
    let cut = state.geometry().cut_height();
    let world = state.scene.world();
    // One pass over the level's shapes, whatever the size of the selection.
    let owners: HashMap<Entity, usize> = ids
        .iter()
        .enumerate()
        .filter_map(|(i, id)| Some((world.entity_for(id)?, i)))
        .collect();
    let mut found: Vec<(usize, Target)> =
        pulsar_scene_model::attachments::enabled_components::<GeometryComponent>(&world)
            .filter_map(|(instance, owner, component)| {
                let order = *owners.get(&owner)?;
                Some((order, read(&world, owner, instance, component, cut)?))
            })
            .collect();
    found.sort_by_key(|(order, _)| *order);
    found.dedup_by_key(|(order, _)| *order);
    let mut list: Vec<Target> = found.into_iter().map(|(_, target)| target).collect();
    hide(&mut list, state);
    list
}

pub(crate) fn component_index(world: &World, id: &str) -> Option<usize> {
    get_components(world, id)
        .iter()
        .position(|c| c.class_name == GEOMETRY_CLASS_NAME)
}

/// Writes a new component value, as one undo step.
pub fn write(state: &mut LevelEditorState, id: &str, component: GeometryComponent) -> bool {
    let Some(index) = component_index(&state.scene.world(), id) else {
        return false;
    };
    execute_command(
        state,
        SceneCommand::SetComponentData {
            id: id.to_string(),
            component_index: index,
            data: ComponentData::Value(Box::new(component)),
        },
    )
    .changed
}

/// The component holding `shape`; a shape edited element by element is no
/// longer the primitive it was made from.
pub fn with_shape(
    component: &GeometryComponent,
    shape: &Shape,
) -> Result<GeometryComponent, String> {
    saved(component, shape).map_err(|e| e.to_string())
}

/// [`with_shape`], with the refusal of a shape that cannot be saved.
pub fn saved(component: &GeometryComponent, shape: &Shape) -> Result<GeometryComponent, Refusal> {
    let mut shape = shape.clone();
    crate::hotspots::keep_fitted(component, &mut shape);
    let mut next = component.clone();
    next.geometry = shape
        .save()
        .map_err(|SaveError::Invalid(refusal)| refusal)?;
    next.shape.clear();
    Ok(next)
}

/// Applies `op` to the object's shape and writes it, as one undo step. Says
/// whether the level changed; a shape too large to save is refused.
pub fn edit(state: &mut LevelEditorState, id: &str, op: &Operation) -> Result<bool, Refusal> {
    let Some(target) = find(state, id) else {
        return Ok(false);
    };
    let applied = apply(&target.shape, op)?;
    let next = saved(&target.component, &applied.shape)?;
    Ok(write(state, id, next))
}

/// Cuts `opening`, in the world's space, through every wall of `targets` behind
/// it. Gives the shapes that changed, by their index in `targets`.
pub fn cut(targets: &[Target], opening: &Opening) -> Result<Vec<(usize, Shape)>, Refusal> {
    let shapes: Vec<(&Shape, Placement)> = targets
        .iter()
        .map(|t| {
            let rotation = DMat3::from_cols(
                t.matrix.x_axis.truncate().normalize_or_zero(),
                t.matrix.y_axis.truncate().normalize_or_zero(),
                t.matrix.z_axis.truncate().normalize_or_zero(),
            );
            (
                &*t.shape,
                Placement {
                    rotation: rotation.to_cols_array_2d(),
                    origin: t.matrix.w_axis.truncate().to_array(),
                },
            )
        })
        .collect();
    Ok(cut_opening(&shapes, opening)?
        .into_iter()
        .enumerate()
        .filter(|(i, shape)| *shape != *targets[*i].shape)
        .collect())
}

/// Adds a geometry object at `position` turned by `rotation`.
pub fn create(
    state: &mut LevelEditorState,
    name: &str,
    component: GeometryComponent,
    position: [f64; 3],
    rotation: [f32; 3],
) -> CommandResult {
    add_object(
        state,
        name,
        ObjectType::Empty,
        Transform {
            position,
            rotation,
            scale: [1.0; 3],
        },
        vec![TypedComponent::new(component)],
    )
}

/// A new object from a primitive.
pub fn create_primitive(
    state: &mut LevelEditorState,
    name: &str,
    primitive: &Primitive,
    position: [f64; 3],
) -> Result<CommandResult, String> {
    let component = GeometryComponent::from_primitive(primitive)?;
    Ok(create(state, name, component, position, [0.0; 3]))
}

/// Takes a gizmo drag's scale into the shape, leaving the object's scale at
/// one. Part of the drag's own undo step.
pub fn bake_scale(
    world: &mut World,
    entity: Entity,
    _before: &engine_backend::scene::TransformValue,
) -> bool {
    use engine_backend::scene::Transform as SceneTransform;
    let Some(now) = world.get::<SceneTransform>(entity).map(|t| t.load()) else {
        return false;
    };
    let scale = now.scale;
    if scale.iter().all(|s| (s - 1.0).abs() < 1e-5) {
        return false;
    }
    let found = pulsar_scene_model::attachments::enabled_components::<GeometryComponent>(world)
        .find(|(_, owner, _)| *owner == entity)
        .map(|(instance, _, component)| (instance, component.clone()));
    let Some((instance, component)) = found else {
        return false;
    };
    let Ok(Some(shape)) = component.load_shape() else {
        return false;
    };
    let all: Vec<_> = shape.vertices().keys().copied().collect();
    let op = Operation::Transform {
        vertices: all,
        pivot: [0.0; 3],
        scale,
        rotation: [0.0; 3],
        offset: [0.0; 3],
    };
    let next = match apply(&shape, &op).map_err(|e| e.to_string()) {
        Ok(applied) => with_shape(&component, &applied.shape),
        Err(error) => Err(error),
    };
    let next = match next {
        Ok(next) => next,
        Err(error) => {
            tracing::warn!("geometry: the scale was not taken into the shape: {error}");
            return false;
        }
    };
    if let Some(mut slot) = world.get_mut::<GeometryComponent>(instance) {
        *slot = next;
    }
    let mut transform = now;
    transform.scale = [1.0; 3];
    if let Some(mut slot) = world.get_mut::<SceneTransform>(entity) {
        slot.set(transform);
    }
    true
}

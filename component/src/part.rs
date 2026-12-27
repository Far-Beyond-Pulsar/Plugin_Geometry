//! The generated part of a shape's object, and the component's lifecycle.

use geometry_api::MaterialEntry;
use meshes_component::components::{
    MeshAssetPath, MeshGeometryKey, StaticMeshComponent, StaticMeshMaterialSlot,
    StaticMeshMaterialSlots,
};
use meshes_component::mesh_cache::{ImportedSurfaceMaterial, MeshSection};
use pulsar_component_lifecycle::{ActorCx, SessionKind, WorldActor};
use pulsar_scene_model::attachments::NewInstance;
use pulsar_scene_model::level_instances::{InternalPart, parts_of};
use pulsar_scene_model::world_ext::{SceneWorldExt, SpawnObject};
use pulsar_scene_model::{ComponentOwner, Visibility};
use pulsar_scenedb::{Entity, World};
use pulsar_world_registry::{ComponentPayload, attach_component};

use crate::mesh::{BuiltMesh, build_mesh};
use crate::{GeometryCollision, GeometryComponent};

/// The generated part of the component instance `instance`, if built.
pub fn part_of(world: &World, instance: Entity) -> Option<Entity> {
    parts_of(world, instance).into_iter().next()
}

fn mesh_component(mesh: &BuiltMesh, materials: &[MaterialEntry]) -> StaticMeshComponent {
    let vertices: Vec<helio_mesh_api::PackedVertex> = (0..mesh.positions.len())
        .map(|i| {
            let t = mesh.tangents[i];
            helio_mesh_api::PackedVertex::from_components(
                mesh.positions[i],
                mesh.normals[i],
                mesh.uvs[i],
                [t[0], t[1], t[2]],
                t[3],
            )
        })
        .collect();
    let slots: Vec<StaticMeshMaterialSlot> = materials
        .iter()
        .enumerate()
        .map(|(i, entry)| {
            let color = entry.blockout_color();
            StaticMeshMaterialSlot {
                name: format!("Slot {}", i + 1),
                material_asset: match color {
                    Some(_) => String::new(),
                    None => entry.material.clone(),
                },
                surface_override: color.map(|c| ImportedSurfaceMaterial {
                    base_color: [c[0], c[1], c[2], 1.0],
                    roughness: 0.85,
                    metallic: 0.0,
                    emissive: [0.0; 3],
                    emissive_intensity: 0.0,
                    alpha: 1.0,
                    ..Default::default()
                }),
                ..Default::default()
            }
        })
        .collect();
    let last = materials.len().saturating_sub(1) as u32;
    StaticMeshComponent {
        mesh_asset: MeshAssetPath::generated(mesh.content),
        geometry_key: MeshGeometryKey(mesh.content),
        material_slots: StaticMeshMaterialSlots { slots },
        mesh_sections: mesh
            .sections
            .iter()
            .map(|&(slot, first_index, index_count)| MeshSection {
                first_index,
                index_count,
                material_slot: (slot as u32).min(last),
            })
            .collect(),
        vertices: vertices.into(),
        indices: mesh.indices.clone().into(),
        bounds_local: mesh.bounds,
        ..Default::default()
    }
}

/// Replaces the part's mesh without touching the saved shape: what a drag
/// shows while it lasts.
pub fn show_mesh(world: &mut World, part: Entity, mesh: &BuiltMesh, materials: &[MaterialEntry]) {
    let instances: Vec<Entity> =
        pulsar_scene_model::attachments::enabled_components::<StaticMeshComponent>(world)
            .filter(|(_, owner, _)| *owner == part)
            .map(|(instance, _, _)| instance)
            .collect();
    let value = mesh_component(mesh, materials);
    for instance in instances {
        if let Some(mut slot) = world.get_mut::<StaticMeshComponent>(instance) {
            *slot = value.clone();
        }
    }
}

/// The lowest corner of a shape: the floor the cut-away view measures from.
pub fn floor_of(shape: &geometry_kernel::Shape) -> Option<f32> {
    shape.vertices().values().map(|p| p[1]).reduce(f32::min)
}

/// How large the cut-away box is: far past any shape.
const SECTION_REACH: f32 = 100_000.0;

/// Cuts everything more than `above` metres over the part's lowest corner out
/// of its drawing, or draws all of it again (`None`). Never saved: the part is
/// generated.
pub fn set_section(world: &mut World, part: Entity, above: Option<f32>) {
    let instances: Vec<Entity> =
        pulsar_scene_model::attachments::enabled_components::<StaticMeshComponent>(world)
            .filter(|(_, owner, _)| *owner == part)
            .map(|(instance, _, _)| instance)
            .collect();
    for instance in instances {
        let Some(mut mesh) = world.get_mut::<StaticMeshComponent>(instance) else {
            continue;
        };
        let floor = mesh
            .source_vertices()
            .iter()
            .map(|v| v.position[1])
            .reduce(f32::min);
        match above.zip(floor) {
            Some((above, floor)) => {
                mesh.cut_away = true;
                mesh.cut_away_center = [0.0, floor + above + SECTION_REACH / 2.0, 0.0];
                mesh.cut_away_size = [SECTION_REACH; 3];
            }
            None => mesh.cut_away_size = [0.0; 3],
        }
    }
}

/// Builds the part of `instance` again from its saved values. An unreadable
/// shape keeps the part it had and says why. A new part replaces the old one
/// so that physics reads the new triangles.
pub fn rebuild(
    world: &mut World,
    owner: Entity,
    instance: Entity,
    kind: SessionKind,
) -> Result<Option<Entity>, String> {
    let Some(component) = world.get::<GeometryComponent>(instance).map(|c| c.clone()) else {
        return Ok(None);
    };
    let shape = component.load_shape().map_err(|e| e.to_string())?;
    for old in parts_of(world, instance) {
        world.despawn_tree(old);
    }
    let Some(shape) = shape.filter(|s| !s.faces().is_empty()) else {
        return Ok(None);
    };
    let materials = component.material_entries();
    let mesh = build_mesh(&shape, &materials, component.smoothing_angle);
    let part = world
        .spawn_object(
            SpawnObject::new("Geometry mesh")
                .with_id(format!(
                    "geometry-part-{:x}-{:x}",
                    instance.bits(),
                    mesh.content as u64
                ))
                .with_parent(Some(owner)),
        )
        .map_err(|e| e.to_string())?;
    world.insert(part, InternalPart { owner, instance });
    attach_component(
        world,
        part,
        NewInstance::new("StaticMeshComponent"),
        ComponentPayload::Value(Box::new(mesh_component(&mesh, &materials))),
    )
    .map_err(|e| e.to_string())?;
    if component.collision != GeometryCollision::None {
        let layer = match component.collision {
            GeometryCollision::PlayerOnly => "PlayerOnly".to_string(),
            _ => component.layer.clone(),
        };
        let collider = serde_json::json!({
            "shape": if component.convex { "ConvexHull" } else { "TriangleMesh" },
            "is_trigger": component.collision == GeometryCollision::Trigger,
            "physics_material": component.physics_material,
            "layer": layer,
        });
        if let Err(error) = attach_component(
            world,
            part,
            NewInstance::new("ColliderComponent"),
            ComponentPayload::Json(collider),
        ) {
            tracing::warn!("geometry: the shape has no collider: {error}");
        }
    }
    // Blocking and trigger volumes are drawn while editing, not in the game.
    if !component.collision.drawn_in_game() && kind != SessionKind::Editor {
        world.insert(
            part,
            Visibility {
                visible: false,
                locked: false,
            },
        );
    }
    Ok(Some(part))
}

impl WorldActor for GeometryComponent {
    fn construct(world: &mut World, cx: &mut ActorCx<'_>, instance: Entity) {
        let Some(owner) = world.get::<ComponentOwner>(instance).map(|l| l.entity()) else {
            return;
        };
        let kind = cx.kind();
        if let Err(error) = rebuild(world, owner, instance, kind) {
            let name = world.stable_id_of(owner).unwrap_or_default().to_string();
            tracing::warn!("geometry of `{name}`: {error}");
        }
    }
}

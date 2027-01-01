//! Work on whole shapes: join, split, detach and apply scale, on the shapes
//! given. The panel passes its selection and the assistant the ids it was sent.
//! Each is one undo step.

use geometry_api::{format_materials, slot_of};
use geometry_kernel::{FaceId, Operation, apply};
use rust_i18n::t;
use ui_level_editor::LevelEditorState;
use ui_level_editor::scene_edit::objects;

use crate::commands::{NewShape, Shapes, Written, label, write_all};
use crate::target::{self, Target};

/// Puts every shape into the first and removes the others.
pub fn join(state: &mut LevelEditorState, targets: &[Target]) -> Result<Written, String> {
    let [first, rest @ ..] = targets else {
        return Err(t!("Geometry.Needs.Objects").to_string());
    };
    if rest.is_empty() {
        return Err(t!("Geometry.Needs.Objects").to_string());
    }
    let ids: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    // Removing an object removes what is under it, the kept one included.
    if !objects::top_level(&state.scene.world(), &ids).contains(&first.id) {
        return Err(t!("Geometry.Needs.KeptOnTop").to_string());
    }
    let mut shape = (*first.shape).clone();
    let mut materials = first.materials();
    for other in rest {
        // The other shape in the first's space.
        let into = first.matrix.inverse() * other.matrix;
        let slots: Vec<u16> = other
            .materials()
            .iter()
            .map(|m| slot_of(&mut materials, m))
            .collect();
        shape.join(&other.shape.placed(into.to_cols_array_2d(), &slots));
    }
    shape.validate().map_err(|e| e.to_string())?;
    let mut component = target::with_shape(&first.component, &shape)?;
    component.materials = format_materials(&materials);
    let shapes = Shapes {
        writes: vec![(first.id.clone(), component)],
        remove: rest.iter().map(|t| t.id.clone()).collect(),
        ..Shapes::default()
    };
    write_all(state, &label("join"), shapes)
}

/// Takes `faces` of `target` into a new object standing where it does.
fn take_out(
    state: &mut LevelEditorState,
    target: &Target,
    faces: &[FaceId],
    label: &str,
    select_added: bool,
) -> Result<Written, String> {
    let (rest, taken) = target.shape.detach(faces);
    if rest.faces().is_empty() || taken.faces().is_empty() {
        return Err(t!("Geometry.Needs.SomeFaces").to_string());
    }
    let kept = target::with_shape(&target.component, &rest)?;
    let new = target::with_shape(&target.component, &taken)?;
    let object = objects::get_object(&state.scene.world(), &target.id)
        .ok_or_else(|| t!("Geometry.Needs.Object").to_string())?;
    let shapes = Shapes {
        writes: vec![(target.id.clone(), kept)],
        add: vec![NewShape {
            name: format!("{} part", object.name),
            component: new,
            transform: object.transform,
            parent: object.parent,
        }],
        select_added,
        ..Shapes::default()
    };
    write_all(state, label, shapes)
}

/// Moves `faces` into a new object.
pub fn detach(
    state: &mut LevelEditorState,
    target: &Target,
    faces: &[FaceId],
    select_added: bool,
) -> Result<Written, String> {
    take_out(
        state,
        target,
        faces,
        &t!("Geometry.Command.detach"),
        select_added,
    )
}

/// Halves a shape that is getting full, by where its faces are along its
/// longest side.
pub fn split(
    state: &mut LevelEditorState,
    target: &Target,
    select_added: bool,
) -> Result<Written, String> {
    let vertices = target.shape.vertices();
    let extent = |axis: usize| {
        let values = vertices.values().map(|p| p[axis]);
        values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
    };
    let axis = (0..3)
        .max_by(|&a, &b| extent(a).total_cmp(&extent(b)))
        .unwrap_or(0);
    let mut centres: Vec<_> = target
        .shape
        .faces()
        .iter()
        .map(|(&id, f)| {
            let sum: f32 = f.outline.iter().map(|v| vertices[v][axis]).sum();
            (sum / f.outline.len() as f32, id)
        })
        .collect();
    centres.sort_by(|a, b| a.0.total_cmp(&b.0));
    let half: Vec<_> = centres[centres.len() / 2..].iter().map(|c| c.1).collect();
    take_out(
        state,
        target,
        &half,
        &t!("Geometry.Command.split"),
        select_added,
    )
}

/// Takes the size each object is shown at, a scaled parent's included, into its
/// corners, and scales the object back so that it is shown the same and a metre
/// of the shape is a metre. Locked and unscaled objects are left.
pub fn apply_scale(state: &mut LevelEditorState, targets: &[Target]) -> Result<Written, String> {
    let mut shapes = Shapes::default();
    for target in targets {
        if target.locked || !target.is_scaled() {
            continue;
        }
        let shown = target.world_scale();
        if shown.iter().any(|s| *s < 1e-4) {
            continue;
        }
        let Some(own) = state
            .scene
            .world()
            .get::<engine_backend::scene::Transform>(target.owner)
            .map(|t| t.load().scale)
        else {
            continue;
        };
        let op = Operation::Transform {
            vertices: target.shape.vertices().keys().copied().collect(),
            pivot: [0.0; 3],
            scale: shown.map(|s| s as f32),
            rotation: [0.0; 3],
            offset: [0.0; 3],
        };
        let shape = apply(&target.shape, &op).map_err(|e| e.to_string())?.shape;
        shapes.writes.push((
            target.id.clone(),
            target::with_shape(&target.component, &shape)?,
        ));
        shapes.scales.push((
            target.id.clone(),
            std::array::from_fn(|i| own[i] / shown[i] as f32),
        ));
    }
    write_all(state, &label("apply_scale"), shapes)
}

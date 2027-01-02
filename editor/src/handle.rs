//! The editor's gizmo on the selected corners, edges or faces. The mode places
//! a tool handle at their middle, turned as their object is; the gizmo moves,
//! turns or scales it, the shapes follow, and the release is one undo step.
//! With Shift held on the handle, moving extrudes.

use engine_backend::scene::tool_handle::{ToolHandle, spawn_tool_handle};
use engine_backend::scene::{Transform, TransformValue};
use geometry_kernel::{Operation, apply};
use glam::{DQuat, DVec3, EulerRot};
use pulsar_scenedb::Entity;
use ui_level_editor::LevelEditorState;

use crate::commands;
use crate::drag::{DragTarget, show, vertices_of};
use crate::state::{Element, GeometryStateExt as _, GeometryTool, Tool};
use crate::target::{self, Target};

/// The handle now in the level, and the pose it was placed at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Handle {
    pub entity: Entity,
    pub base: TransformValue,
}

/// Whether a press belongs to the gizmo and not to picking. With whole objects
/// selected the mode passes presses on anyway.
pub fn takes_press(element: Element, on_handle: bool) -> bool {
    on_handle && element != Element::Object
}

fn rotation_of(t: &TransformValue) -> DQuat {
    DQuat::from_euler(
        EulerRot::YXZ,
        f64::from(t.rotation[1]).to_radians(),
        f64::from(t.rotation[0]).to_radians(),
        f64::from(t.rotation[2]).to_radians(),
    )
}

/// Where the handle belongs: the owner and the pose, or `None` when there is
/// nothing selected for it to move.
fn wanted(state: &LevelEditorState) -> Option<(Entity, TransformValue)> {
    let tool = state.geometry();
    if state.play.pie.active
        || tool.tool != Tool::Select
        || tool.element == Element::Object
        || tool.drag.is_some()
    {
        return None;
    }
    let mut sum = DVec3::ZERO;
    let mut count = 0;
    let mut first: Option<Target> = None;
    for target in target::selected(state) {
        let Some(elements) = tool.selection.get(&target.id).filter(|_| !target.locked) else {
            continue;
        };
        for v in vertices_of(&target.shape, elements) {
            if let Some(&p) = target.shape.vertices().get(&v) {
                sum += target.world_point(p);
                count += 1;
                first.get_or_insert_with(|| target.clone());
            }
        }
    }
    let first = first?;
    let (y, x, z) = first
        .matrix
        .to_scale_rotation_translation()
        .1
        .to_euler(EulerRot::YXZ);
    let pose = TransformValue {
        position: (sum / f64::from(count)).to_array(),
        rotation: [x, y, z].map(|a| a.to_degrees() as f32),
        scale: [1.0; 3],
    };
    Some((first.owner, pose))
}

fn pose_of(state: &LevelEditorState, entity: Entity) -> Option<TransformValue> {
    let world = state.scene.world();
    world.get::<ToolHandle>(entity)?;
    world.get::<Transform>(entity).map(|t| t.load())
}

/// Takes the handle out of the level, with any preview.
pub fn remove(state: &mut LevelEditorState) {
    let tool = state.geometry();
    for dragged in &tool.handle_preview {
        show(state, dragged, &dragged.target.shape);
    }
    if let Some(handle) = tool.handle
        && pose_of(state, handle.entity).is_some()
    {
        state.scene.world_mut().despawn(handle.entity);
    }
    if tool.handle.is_some() || !tool.handle_preview.is_empty() {
        let tool = state.geometry_mut();
        tool.handle_seen = None;
        tool.handle = None;
        tool.handle_preview = Vec::new();
    }
}

/// Keeps the handle on the selection, and shows the shapes as a drag of it
/// leaves them. Writes only when something changed.
pub fn sync(state: &mut LevelEditorState) {
    let tool = state.geometry();
    if let Some(handle) = tool.handle
        && let Some(now) = pose_of(state, handle.entity)
        && now != handle.base
    {
        // The gizmo is dragging it: it stays where it is until the release.
        preview(state, &handle.base, &now);
        return;
    }
    // Placing it reads the level's shapes: only when something changed.
    let seen = (
        tool.revision,
        state.scene.world().revision(),
        state.scene.selected_objects(),
    );
    if tool.handle_seen.as_ref() == Some(&seen) {
        return;
    }
    // Not through `geometry_mut`, which would count as a change itself.
    state.editor.plugins.get_mut::<GeometryTool>().handle_seen = Some(seen);
    let Some((owner, pose)) = wanted(state) else {
        remove(state);
        return;
    };
    if let Some(handle) = tool.handle
        && handle.base == pose
        && state
            .scene
            .world()
            .get::<ToolHandle>(handle.entity)
            .is_some_and(|h| h.owner == owner)
    {
        return;
    }
    remove(state);
    let entity = spawn_tool_handle(&mut state.scene.world_mut(), owner, pose);
    state.geometry_mut().handle = Some(Handle { entity, base: pose });
}

/// What a drag of the handle from `base` to `now` does to one shape, taken
/// `fraction` of the way.
fn operation(
    dragged: &DragTarget,
    base: &TransformValue,
    now: &TransformValue,
    fraction: f64,
    extrude: bool,
    soft_radius: Option<f32>,
) -> Option<Operation> {
    let target = &dragged.target;
    let elements = &dragged.elements;
    let vertices = vertices_of(&target.shape, elements);
    if vertices.is_empty() {
        return None;
    }
    let pivot = target.local_point(DVec3::from_array(base.position));
    let moved = target.local_point(DVec3::from_array(now.position));
    let offset = ((moved - pivot) * fraction).as_vec3().to_array();
    let object = target.matrix.to_scale_rotation_translation().1;
    let turn = DQuat::IDENTITY.slerp(object.inverse() * rotation_of(now), fraction);
    let scale: [f32; 3] = std::array::from_fn(|i| 1.0 + (now.scale[i] - 1.0) * fraction as f32);
    let turned = turn.angle_between(DQuat::IDENTITY) > 1e-4;
    let scaled = now.scale.iter().any(|s| (s - 1.0).abs() > 1e-5);
    if turned || scaled {
        let (z, y, x) = turn.to_euler(EulerRot::ZYX);
        return Some(Operation::Transform {
            vertices,
            pivot: pivot.as_vec3().to_array(),
            scale,
            rotation: [x, y, z].map(|a| a.to_degrees() as f32),
            offset,
        });
    }
    let faces: Vec<_> = elements.faces.iter().copied().collect();
    let edges: Vec<_> = elements.edges.iter().copied().collect();
    Some(match () {
        () if extrude && !faces.is_empty() => Operation::ExtrudeFaces { faces, offset },
        () if extrude && !edges.is_empty() => Operation::ExtrudeEdges { edges, offset },
        () if soft_radius.is_some() => Operation::SoftMove {
            vertices,
            offset,
            radius: soft_radius?,
        },
        () if !faces.is_empty() => Operation::MoveFaces { faces, offset },
        () if !edges.is_empty() => Operation::MoveEdges { edges, offset },
        () => Operation::MoveVertices { vertices, offset },
    })
}

/// Shows the shapes with the handle at `now`. A change a shape refuses stops at
/// the last one it takes.
fn preview(state: &mut LevelEditorState, base: &TransformValue, now: &TransformValue) {
    let tool = state.geometry();
    let soft = tool.soft.then_some(tool.numbers.soft_radius);
    let mut shown = tool.handle_preview.clone();
    if shown.is_empty() {
        shown = target::selected(state)
            .into_iter()
            .filter(|t| !t.locked)
            .filter_map(|target| {
                let elements = tool.selection.get(&target.id)?.clone();
                (!elements.is_empty()).then(|| DragTarget {
                    preview: (*target.shape).clone(),
                    target,
                    elements,
                })
            })
            .collect();
    }
    let mut message = None;
    let mut changed = tool.handle_preview.is_empty() && !shown.is_empty();
    for dragged in &mut shown {
        let attempt = |fraction: f64| {
            operation(dragged, base, now, fraction, tool.handle_extrude, soft)
                .map(|op| apply(&dragged.target.shape, &op))
        };
        let shape = match attempt(1.0) {
            None => (*dragged.target.shape).clone(),
            Some(Ok(applied)) => applied.shape,
            Some(Err(refusal)) => {
                message = Some(refusal.to_string());
                let (mut low, mut high) = (0.0, 1.0);
                let mut best = (*dragged.target.shape).clone();
                for _ in 0..8 {
                    let mid = (low + high) * 0.5;
                    match attempt(mid) {
                        Some(Ok(applied)) => (best, low) = (applied.shape, mid),
                        _ => high = mid,
                    }
                }
                best
            }
        };
        if shape != dragged.preview {
            show(state, dragged, &shape);
            dragged.preview = shape;
            changed = true;
        }
    }
    if changed {
        let tool = state.geometry_mut();
        tool.message = message;
        tool.handle_preview = shown;
    }
}

/// The gizmo let go of a handle: the shapes it shows are saved, one undo step.
pub fn moved(state: &mut LevelEditorState, entity: Entity, before: &TransformValue) {
    let Some(handle) = state.geometry().handle.filter(|h| h.entity == entity) else {
        return;
    };
    let Some(now) = pose_of(state, entity) else {
        return;
    };
    preview(state, before, &now);
    let shown = std::mem::take(&mut state.geometry_mut().handle_preview);
    let writes: Vec<_> = shown
        .iter()
        .filter(|d| d.preview != *d.target.shape)
        .filter_map(|d| {
            let component = target::with_shape(&d.target.component, &d.preview)
                .map_err(|e| tracing::warn!("geometry: {e}"))
                .ok()?;
            Some((d.target.id.clone(), component))
        })
        .collect();
    if let Err(error) = commands::write_components(state, "move", writes, Vec::new()) {
        state.geometry_mut().message = Some(error);
    }
    commands::prune_selection(state);
    state.geometry_mut().handle_extrude = false;
    // Back onto the elements as they are now.
    state.scene.world_mut().despawn(handle.entity);
    let tool = state.geometry_mut();
    tool.handle = None;
    tool.handle_seen = None;
    sync(state);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_taken_before_picking_an_element() {
        for element in [Element::Vertex, Element::Edge, Element::Face] {
            assert!(takes_press(element, true));
            assert!(!takes_press(element, false));
        }
        assert!(!takes_press(Element::Object, true));
    }
}

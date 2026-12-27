//! Sweeping a rectangle along a spline object: a wall, a kerb or a pipe run
//! that follows the curve. The spline is read as saved data, through the
//! splines plugin's class contract; without that plugin there is nothing to
//! sweep along.

use glam::DVec3;
use geometry_component::GeometryComponent;
use geometry_kernel::{Shape, sweep};
use pulsar_world_registry::class_access::Class;
use rust_i18n::t;
use ui_level_editor::LevelEditorState;
use ui_level_editor::scene_edit::components::get_components;

use crate::state::GeometryStateExt as _;
use crate::target;

/// Samples per segment of a curved spline.
const SAMPLES: usize = 8;

/// The path through `points`: straight, or a smooth curve through them.
fn sample(points: &[DVec3], closed: bool, curved: bool) -> Vec<DVec3> {
    let n = points.len();
    if !curved || n < 3 {
        return points.to_vec();
    }
    let segments = if closed { n } else { n - 1 };
    let at = |i: isize| {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else {
            points[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let mut out = Vec::new();
    for s in 0..segments as isize {
        let (p0, p1, p2, p3) = (at(s - 1), at(s), at(s + 1), at(s + 2));
        for k in 0..SAMPLES {
            let t = k as f64 / SAMPLES as f64;
            let (t2, t3) = (t * t, t * t * t);
            out.push(
                (p1 * 2.0
                    + (p2 - p0) * t
                    + (p0 * 2.0 - p1 * 5.0 + p2 * 4.0 - p3) * t2
                    + (p1 * 3.0 - p0 - p2 * 3.0 + p3) * t3)
                    * 0.5,
            );
        }
    }
    if !closed {
        out.push(points[n - 1]);
    }
    out
}

/// The selected spline object's path in the world.
fn spline_path(state: &LevelEditorState) -> Option<(Vec<DVec3>, bool)> {
    let id = state.scene.selected_object()?;
    let world = state.scene.world();
    let data = get_components(&world, &id)
        .into_iter()
        .find(|c| c.class_name == "SplineComponent")?
        .data;
    let points: Vec<[f64; 3]> = data
        .get("points")?
        .as_array()?
        .iter()
        .filter_map(|p| serde_json::from_value(p.get("position")?.clone()).ok())
        .collect();
    let closed = data.get("closed").and_then(|v| v.as_bool()).unwrap_or(false);
    let curved = data
        .get("algorithm")
        .is_none_or(|a| !a.to_string().to_ascii_lowercase().contains("linear"));
    let entity = pulsar_scene_model::world_ext::SceneWorldExt::entity_for(&*world, &id)?;
    let matrix = pulsar_scene_model::hierarchy_transform::world_matrix_of(&world, entity)?;
    let placed: Vec<DVec3> = points
        .iter()
        .map(|&p| matrix.transform_point3(DVec3::from_array(p)))
        .collect();
    (placed.len() >= 2).then(|| (sample(&placed, closed, curved), closed))
}

/// Whether a spline is selected to sweep along. Asked each time the panel
/// draws, so it only looks for the class.
pub fn can_sweep(state: &LevelEditorState) -> bool {
    let Some(id) = state.scene.selected_object() else {
        return false;
    };
    let world = state.scene.world();
    pulsar_scene_model::world_ext::SceneWorldExt::entity_for(&*world, &id)
        .zip(Class::named("SplineComponent"))
        .is_some_and(|(entity, class)| class.on(&world, entity).is_some())
}

/// A shape of the profile `width` by `height` along `path`, about its first
/// point.
pub fn shape_along(path: &[DVec3], closed: bool, width: f32, height: f32) -> Result<Shape, String> {
    let origin = *path.first().ok_or("an empty path")?;
    let local: Vec<[f32; 3]> = path
        .iter()
        .map(|&p| {
            let d = p - origin;
            [d.x as f32, d.y as f32, d.z as f32]
        })
        .collect();
    let half = width / 2.0;
    let profile = [[-half, 0.0], [half, 0.0], [half, height], [-half, height]];
    sweep(&profile, &local, closed).map_err(|e| e.to_string())
}

/// Adds the swept shape for the selected spline.
pub fn create(state: &mut LevelEditorState) {
    let numbers = state.geometry().numbers;
    let result = spline_path(state)
        .ok_or_else(|| t!("Geometry.Needs.Spline").to_string())
        .and_then(|(path, closed)| {
            let shape = shape_along(&path, closed, numbers.sweep_width, numbers.height)?;
            let component = GeometryComponent {
                geometry: shape.save().map_err(|e| e.to_string())?,
                ..GeometryComponent::default()
            };
            let at = path[0].to_array();
            target::create(
                state,
                &t!("Geometry.Name.sweep"),
                component,
                at,
                [0.0; 3],
            );
            Ok(())
        });
    state.geometry_mut().message = result.err();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_follows_a_bent_path() {
        let path = [DVec3::ZERO, DVec3::new(4.0, 0.0, 0.0), DVec3::new(4.0, 0.0, 4.0)];
        let shape = shape_along(&sample(&path, false, true), false, 0.2, 2.0).unwrap();
        assert!(shape.is_closed());
        assert!(shape.volume() > 2.0);
    }
}

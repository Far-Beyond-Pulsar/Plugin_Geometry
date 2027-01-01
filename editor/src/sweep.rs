//! Sweeping a rectangle along a spline object: a wall, a kerb or a pipe run
//! that follows the curve. A wide, low profile makes a road. The curve is the
//! splines plugin's own, read through its api; without that plugin there is
//! nothing to sweep along.

use geometry_component::GeometryComponent;
use geometry_kernel::{Shape, sweep};
use glam::DVec3;
use rust_i18n::t;
use splines_api::{Curve, CurveAlgorithm, SplineCurve};
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;
use crate::target;

/// Samples per segment of a curved spline.
const SAMPLES: usize = 8;

/// The points a sweep goes through along `curve`, in the spline's own space:
/// the control points of straight segments, and `SAMPLES` to a curved one.
fn sample(curve: &Curve<'_>) -> Vec<DVec3> {
    let per_segment = if curve.algorithm == CurveAlgorithm::Linear {
        1
    } else {
        SAMPLES
    };
    let count = curve.segment_count() * per_segment;
    // A closed curve ends where it starts.
    let last = if curve.closed {
        count.saturating_sub(1)
    } else {
        count
    };
    if count == 0 {
        return Vec::new();
    }
    (0..=last)
        .map(|i| {
            let [x, y, z] = curve.evaluate(i as f32 / count as f32);
            DVec3::new(x.into(), y.into(), z.into())
        })
        .collect()
}

/// The path in the world of the spline on the object `id`, and whether it is
/// closed.
fn spline_path(state: &LevelEditorState, id: &str) -> Option<(Vec<DVec3>, bool)> {
    let world = state.scene.world();
    let entity = pulsar_scene_model::world_ext::SceneWorldExt::entity_for(&*world, id)?;
    let splines = SplineCurve::resolve()?;
    let spline = splines.on(&world, entity)?;
    let curve = Curve {
        points: splines.points.get(&world, spline)?,
        algorithm: *splines.algorithm.get(&world, spline)?,
        closed: *splines.closed.get(&world, spline)?,
        tension: *splines.tension.get(&world, spline)?,
    };
    let matrix = pulsar_scene_model::hierarchy_transform::world_matrix_of(&world, entity)?;
    let placed: Vec<DVec3> = sample(&curve)
        .into_iter()
        .map(|p| matrix.transform_point3(p))
        .collect();
    (placed.len() >= 2).then_some((placed, curve.closed))
}

/// Whether a spline is selected to sweep along. Asked each time the panel
/// draws, so it only looks for the class.
pub fn can_sweep(state: &LevelEditorState) -> bool {
    let Some(id) = state.scene.selected_object() else {
        return false;
    };
    let world = state.scene.world();
    pulsar_scene_model::world_ext::SceneWorldExt::entity_for(&*world, &id)
        .zip(SplineCurve::resolve())
        .is_some_and(|(entity, splines)| splines.on(&world, entity).is_some())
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

/// A profile swept along the spline on the object `id`, and where it stands.
pub fn component_along(
    state: &LevelEditorState,
    id: &str,
    width: f32,
    height: f32,
) -> Result<(GeometryComponent, [f64; 3]), String> {
    let (path, closed) =
        spline_path(state, id).ok_or_else(|| t!("Geometry.Needs.Spline").to_string())?;
    let shape = shape_along(&path, closed, width, height)?;
    let component = GeometryComponent {
        geometry: shape.save().map_err(|e| e.to_string())?,
        ..GeometryComponent::default()
    };
    Ok((component, path[0].to_array()))
}

/// Adds the swept shape for the selected spline.
pub fn create(state: &mut LevelEditorState) {
    let numbers = state.geometry().numbers;
    let result = state
        .scene
        .selected_object()
        .ok_or_else(|| t!("Geometry.Needs.Spline").to_string())
        .and_then(|id| component_along(state, &id, numbers.sweep_width, numbers.height))
        .map(|(component, at)| {
            target::create(state, &t!("Geometry.Name.sweep"), component, at, [0.0; 3]);
        });
    state.geometry_mut().message = result.err();
}

#[cfg(test)]
mod tests {
    use splines_api::SplinePoint;

    use super::*;

    fn bend(algorithm: CurveAlgorithm, points: &[SplinePoint]) -> Vec<DVec3> {
        sample(&Curve {
            points,
            algorithm,
            closed: false,
            tension: 0.0,
        })
    }

    #[test]
    fn a_wall_follows_a_bent_path() {
        let points = [[0.0; 3], [4.0, 0.0, 0.0], [4.0, 0.0, 4.0]].map(SplinePoint::new);
        let path = bend(CurveAlgorithm::CatmullRom, &points);
        assert_eq!(path.len(), 2 * SAMPLES + 1);
        let shape = shape_along(&path, false, 0.2, 2.0).unwrap();
        assert!(shape.is_closed());
        assert!(shape.volume() > 2.0);
        // Straight segments need no more than their ends.
        assert_eq!(bend(CurveAlgorithm::Linear, &points).len(), 3);
    }

    #[test]
    fn handles_shape_the_path() {
        let mut points = [[0.0; 3], [4.0, 0.0, 0.0]].map(SplinePoint::new);
        points[0].leave = [0.0, 0.0, 2.0];
        points[1].arrive = [0.0, 0.0, -2.0];
        let path = bend(CurveAlgorithm::Bezier, &points);
        assert!(path.iter().any(|p| p.z > 1.0), "{path:?}");
    }
}

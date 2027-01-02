//! Dragging elements: the mesh follows the pointer while the saved shape waits
//! for the release, which is one undo step. An offset the shape refuses stops
//! at the last one it takes.

use geometry_component::{build_mesh, show_mesh};
use geometry_kernel::{FaceId, Operation, Shape, VertexId, apply};
use glam::{DVec2, DVec3};
use ui_level_editor::LevelEditorState;

use crate::state::{Elements, GeometryStateExt as _, Manipulator};
use crate::target::{self, Target};

/// How many times a refused offset is halved to find the last valid one.
const BISECTIONS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragKind {
    /// Faces along their normal.
    Push,
    /// On the ground plane through where the drag began.
    Move,
    Rotate,
    Scale,
    /// New faces built behind the moved ones.
    Extrude,
    /// Whole objects copied along the drag.
    Copy,
}

#[derive(Clone)]
pub struct DragTarget {
    pub target: Target,
    pub elements: Elements,
    /// The shape the preview shows.
    pub preview: Shape,
}

#[derive(Clone)]
pub struct Drag {
    pub kind: DragKind,
    pub targets: Vec<DragTarget>,
    /// Where the drag began, in the world.
    pub start: DVec3,
    pub start_pointer: DVec2,
    /// The axis of a push.
    pub axis: DVec3,
    /// The current offset (world), turn in degrees or factor.
    pub offset: DVec3,
    pub angle: f32,
    pub factor: f32,
    /// A distance typed during the drag.
    pub typed: String,
    /// How many copies a copy drag makes.
    pub copies: u32,
    /// The pointer moved far enough to be a drag, not a click.
    pub moved: bool,
}

/// The vertices an element selection moves.
pub fn vertices_of(shape: &Shape, elements: &Elements) -> Vec<VertexId> {
    let mut set = elements.vertices.clone();
    set.extend(elements.edges.iter().flat_map(|&(a, b)| [a, b]));
    for f in &elements.faces {
        if let Some(face) = shape.faces().get(f) {
            set.extend(face.loops().flatten().copied());
        }
    }
    set.into_iter().collect()
}

fn centre(shape: &Shape, vertices: &[VertexId]) -> [f32; 3] {
    let mut sum = glam::Vec3::ZERO;
    for v in vertices {
        sum += glam::Vec3::from_array(shape.vertices()[v]);
    }
    (sum / vertices.len().max(1) as f32).to_array()
}

/// The edit `fraction` of the way through a drag, for one object.
pub fn operation(
    drag: &Drag,
    dragged: &DragTarget,
    fraction: f64,
    soft_radius: Option<f32>,
) -> Option<Operation> {
    let shape = &dragged.target.shape;
    let elements = &dragged.elements;
    let faces: Vec<FaceId> = elements.faces.iter().copied().collect();
    let edges: Vec<_> = elements.edges.iter().copied().collect();
    let vertices = vertices_of(shape, elements);
    if vertices.is_empty() {
        return None;
    }
    let offset = dragged.target.local_vector(drag.offset * fraction);
    Some(match drag.kind {
        DragKind::Copy => return None,
        DragKind::Rotate => Operation::Transform {
            pivot: centre(shape, &vertices),
            vertices,
            scale: [1.0; 3],
            rotation: [0.0, drag.angle * fraction as f32, 0.0],
            offset: [0.0; 3],
        },
        DragKind::Scale => {
            let f = 1.0 + (drag.factor - 1.0) * fraction as f32;
            Operation::Transform {
                pivot: centre(shape, &vertices),
                vertices,
                scale: [f; 3],
                rotation: [0.0; 3],
                offset: [0.0; 3],
            }
        }
        DragKind::Extrude if !faces.is_empty() => Operation::ExtrudeFaces { faces, offset },
        DragKind::Extrude if !edges.is_empty() => Operation::ExtrudeEdges { edges, offset },
        DragKind::Extrude => return None,
        _ if soft_radius.is_some() => Operation::SoftMove {
            vertices,
            offset,
            radius: soft_radius?,
        },
        _ if !faces.is_empty() => Operation::MoveFaces { faces, offset },
        _ if !edges.is_empty() => Operation::MoveEdges { edges, offset },
        _ => Operation::MoveVertices { vertices, offset },
    })
}

/// The nearest valid result to the drag's offset: the whole of it, or the
/// farthest fraction found by halving. Also why it stopped short.
pub fn preview_shape(
    drag: &Drag,
    dragged: &DragTarget,
    soft_radius: Option<f32>,
) -> (Shape, Option<(String, Vec<FaceId>)>) {
    let shape = &dragged.target.shape;
    let attempt =
        |fraction: f64| operation(drag, dragged, fraction, soft_radius).map(|op| apply(shape, &op));
    match attempt(1.0) {
        None => ((**shape).clone(), None),
        Some(Ok(applied)) => (applied.shape, None),
        Some(Err(refusal)) => {
            let (mut low, mut high) = (0.0, 1.0);
            let mut best = (**shape).clone();
            for _ in 0..BISECTIONS {
                let mid = (low + high) * 0.5;
                match attempt(mid) {
                    Some(Ok(applied)) => {
                        best = applied.shape;
                        low = mid;
                    }
                    _ => high = mid,
                }
            }
            (best, Some((refusal.to_string(), refusal.faces)))
        }
    }
}

pub(crate) fn show(state: &mut LevelEditorState, dragged: &DragTarget, shape: &Shape) {
    let materials = dragged.target.materials();
    let mesh = build_mesh(shape, &materials, dragged.target.component.smoothing_angle);
    let mut world = state.scene.world_mut();
    if let Some(part) = dragged.target.part(&world) {
        show_mesh(&mut world, part, &mesh, &materials);
    }
}

/// Recomputes and shows the preview after the drag changed.
pub fn update(state: &mut LevelEditorState) {
    let tool = state.geometry();
    let Some(mut drag) = tool.drag else {
        return;
    };
    let soft = tool.soft.then_some(tool.numbers.soft_radius);
    let mut problem = None;
    let mut faults = Vec::new();
    for i in 0..drag.targets.len() {
        let (shape, refused) = preview_shape(&drag, &drag.targets[i], soft);
        if let Some((message, faces)) = refused {
            let id = drag.targets[i].target.id.clone();
            faults.extend(faces.into_iter().map(|f| (id.clone(), f)));
            problem = Some(message);
        }
        if shape != drag.targets[i].preview {
            show(state, &drag.targets[i], &shape);
            drag.targets[i].preview = shape;
        }
    }
    let tool = state.geometry_mut();
    tool.message = problem;
    tool.faults = faults;
    tool.drag = Some(drag);
}

/// Ends a drag: the previewed shapes are saved, one undo step.
pub fn finish(state: &mut LevelEditorState) {
    let Some(drag) = state.geometry().drag else {
        return;
    };
    state.geometry_mut().drag = None;
    state.geometry_mut().faults.clear();
    let changed: Vec<_> = drag
        .targets
        .iter()
        .filter(|d| d.preview != *d.target.shape)
        .filter_map(|d| {
            let component = target::with_shape(&d.target.component, &d.preview)
                .map_err(|e| tracing::warn!("geometry: {e}"))
                .ok()?;
            Some((d.target.id.clone(), component))
        })
        .collect();
    if let Err(error) = crate::commands::write_components(state, "move", changed, Vec::new()) {
        state.geometry_mut().message = Some(error);
    }
    crate::commands::prune_selection(state);
}

/// Stops a drag and shows the saved shapes again.
pub fn cancel(state: &mut LevelEditorState) {
    let Some(drag) = state.geometry().drag else {
        return;
    };
    for dragged in &drag.targets {
        show(state, dragged, &dragged.target.shape);
    }
    let tool = state.geometry_mut();
    tool.drag = None;
    tool.faults.clear();
    tool.message = None;
}

/// The kind of drag a press starts.
pub fn kind_for(manipulator: Manipulator, extrude: bool, faces: bool) -> DragKind {
    if extrude {
        return DragKind::Extrude;
    }
    match manipulator {
        Manipulator::Push if faces => DragKind::Push,
        Manipulator::Push | Manipulator::Move => DragKind::Move,
        Manipulator::Rotate => DragKind::Rotate,
        Manipulator::Scale => DragKind::Scale,
    }
}

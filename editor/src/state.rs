//! The Geometry tool's state: what is being edited, with which tool, and the
//! numbers the tools use. Held in the level editor's plugin states, so the
//! mode and its panel see the same thing.

use std::collections::{BTreeMap, BTreeSet};

use geometry_kernel::{FaceId, VertexId};
use ui_level_editor::LevelEditorState;
use ui_level_editor::plugin_state;

use crate::drag::Drag;

/// What a click selects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Element {
    Vertex,
    Edge,
    #[default]
    Face,
    Object,
}

/// What a click or drag does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Block,
    Stairs,
    Ramp,
    Cylinder,
    Arch,
    Polygon,
    Opening,
    Cut,
    Clip,
    Measure,
}

/// What dragging a selection does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Manipulator {
    /// Faces push and pull along their normal; corners and edges move on the
    /// ground plane.
    #[default]
    Push,
    Move,
    Rotate,
    Scale,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Elements {
    pub vertices: BTreeSet<VertexId>,
    pub edges: BTreeSet<(VertexId, VertexId)>,
    pub faces: BTreeSet<FaceId>,
}

impl Elements {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.edges.is_empty() && self.faces.is_empty()
    }
}

/// The numbers the tools and operations use, edited in the panel.
#[derive(Clone, Debug)]
pub struct Numbers {
    pub grid: f32,
    pub height: f32,
    pub step_height: f32,
    pub sides: u32,
    pub hollow: f32,
    pub inset: f32,
    pub bevel: f32,
    pub thicken: f32,
    pub soft_radius: f32,
    pub opening_depth: f32,
    pub extrude: f32,
    pub sweep_width: f32,
    /// How far above a shape's floor the cut-away view stops drawing it.
    pub cut_height: f32,
}

impl Default for Numbers {
    fn default() -> Self {
        Self {
            grid: 0.25,
            height: 3.0,
            step_height: 0.2,
            sides: 16,
            hollow: 0.2,
            inset: 0.2,
            bevel: 0.1,
            thicken: 0.2,
            soft_radius: 1.0,
            opening_depth: 1.0,
            extrude: 1.0,
            sweep_width: 0.3,
            cut_height: 2.2,
        }
    }
}

/// A shape being drawn and not yet in the level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Draft {
    /// World points: a base rectangle's corners, a polygon's outline, or a
    /// cut's or a measurement's ends.
    pub points: Vec<[f64; 3]>,
    /// The base is down and the height follows the pointer.
    pub raising: bool,
    pub height: f32,
    /// The pointer's point, for a line that follows it.
    pub cursor: Option<[f64; 3]>,
    /// The face a rectangle is drawn on: object id and normal (world).
    pub face: Option<(String, FaceId, [f64; 3])>,
}

#[derive(Clone, Default)]
pub struct GeometryTool {
    pub element: Element,
    pub tool: Tool,
    pub manipulator: Manipulator,
    pub selection: BTreeMap<String, Elements>,
    pub numbers: Numbers,
    pub draft: Draft,
    /// The knife's first point: object, edge and place along it.
    pub cut_from: Option<(String, (VertexId, VertexId), f32)>,
    pub drag: Option<Drag>,
    /// Why the last edit was refused, and the faces at fault.
    pub message: Option<String>,
    pub faults: Vec<(String, FaceId)>,
    pub xray: bool,
    pub guides: bool,
    pub cut_away: bool,
    /// Keep fitted is off: faces a hotspot sheet is laid on from now are not
    /// laid again when they change size.
    pub fit_loosely: bool,
    /// The project's named opening sizes, read when the tool starts.
    pub openings: std::sync::Arc<Vec<geometry_api::OpeningPreset>>,
    /// The chosen size the Opening tool places.
    pub preset: Option<usize>,
    /// Shapes someone else had selected that the user was already told about.
    pub warned: std::collections::BTreeSet<String>,
    /// The gizmo's handle on the selected elements.
    pub handle: Option<crate::handle::Handle>,
    /// What the handle was last placed for: tool and world revisions, and the
    /// selected objects.
    pub handle_seen: Option<(u64, u64, Vec<String>)>,
    /// The shapes as a gizmo drag shows them.
    pub handle_preview: Vec<crate::drag::DragTarget>,
    /// Shift was held on the handle: its drag extrudes.
    pub handle_extrude: bool,
    /// The walls the cut-away view leaves out now.
    pub walls: crate::view::Walls,
    /// The width, height and sill of the last opening cut.
    pub last_opening: Option<[f32; 3]>,
    /// The project's character size, read when a tool starts.
    pub player: crate::overlay::Player,
    /// The last copied face alignment.
    pub copied: Option<geometry_kernel::Alignment>,
    pub copied_material: Option<geometry_api::MaterialEntry>,
    /// Seed of the hotspot choice (Shuffle advances it).
    pub seed: u32,
    /// V is held: drags snap to corners.
    pub snap_to_corner: bool,
    /// Soft move falls off around the moved corners.
    pub soft: bool,
    /// Filter of the "All operations" list; `None`: closed.
    pub search: Option<String>,
    /// Bumped on every change the panel should show.
    pub revision: u64,
}

plugin_state!(GeometryTool);

impl GeometryTool {
    /// The cut-away height while the view is on.
    pub fn cut_height(&self) -> Option<f32> {
        self.cut_away.then_some(self.numbers.cut_height)
    }
}

/// Shorthand for the tool's state.
pub trait GeometryStateExt {
    fn geometry(&self) -> GeometryTool;
    fn geometry_mut(&mut self) -> &mut GeometryTool;
}

impl GeometryStateExt for LevelEditorState {
    fn geometry(&self) -> GeometryTool {
        self.editor.plugins.get_or_default()
    }

    fn geometry_mut(&mut self) -> &mut GeometryTool {
        let tool: &mut GeometryTool = self.editor.plugins.get_mut();
        tool.revision += 1;
        tool
    }
}

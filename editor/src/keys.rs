//! The Geometry mode's keys, each an action the Keyboard Shortcuts window
//! lists and can change. V held while dragging (snap to corners), the numbers
//! typed during a drag and Escape are not actions: the mode reads them itself.

use gpui::{Action, App};
use ui_level_editor::{LevelEditorState, TransformTool};

use crate::commands::{self, Command};
use crate::mode::{GeometryMode, set_element};
use crate::state::{Element, GeometryStateExt as _, Manipulator, Tool};

/// One key: what the panel calls it, its default and what it does.
pub struct Shortcut {
    /// The button it is shown on: a command's id, or `Tool.Block` and alike.
    pub shows: &'static str,
    pub id: &'static str,
    pub keys: &'static str,
    pub action: fn() -> Box<dyn Action>,
    pub run: fn(&mut LevelEditorState) -> bool,
}

/// The key context while the mode is selected, and while it drags: numbers
/// typed during a drag are not shortcuts.
pub const CONTEXT: &str = "GeometryTool";
pub const DRAG_CONTEXT: &str = "GeometryTool GeometryDragging";
pub const PREDICATE: &str = "GeometryTool && !GeometryDragging";

macro_rules! shortcuts {
    ($($action:ident, $shows:literal, $keys:literal, $run:expr;)*) => {
        gpui::actions!(geometry, [$($action,)*]);

        pub static SHORTCUTS: &[Shortcut] = &[$(Shortcut {
            shows: $shows,
            id: concat!("geometry.", stringify!($action)),
            keys: $keys,
            action: || Box::new($action),
            // During a drag a key is a typed number or the mode's own. The
            // context says so too, but lags until the panel is drawn again.
            run: |state| {
                let run: fn(&mut LevelEditorState) -> bool = $run;
                state.geometry().drag.is_none() && run(state)
            },
        },)*];
    };
}

fn element(state: &mut LevelEditorState, element: Element) -> bool {
    set_element(state, element);
    true
}

fn tool(state: &mut LevelEditorState, tool: Tool) -> bool {
    GeometryMode::set_tool(state, tool);
    true
}

fn run(state: &mut LevelEditorState, command: Command) -> bool {
    commands::run(state, command);
    true
}

/// Chooses what a drag on the elements does, and the editor's gizmo with it;
/// Push leaves the faces themselves to drag, with no gizmo.
pub fn set_manipulator(state: &mut LevelEditorState, manipulator: Manipulator) {
    state.editor.set_tool(match manipulator {
        Manipulator::Push => TransformTool::Select,
        Manipulator::Move => TransformTool::Move,
        Manipulator::Rotate => TransformTool::Rotate,
        Manipulator::Scale => TransformTool::Scale,
    });
    state.geometry_mut().manipulator = manipulator;
}

/// With whole objects selected, Q, W, E and R stay the editor's own tools and
/// gizmo.
fn editors_own(state: &LevelEditorState) -> bool {
    let tool = state.geometry();
    tool.element == Element::Object && tool.tool == Tool::Select
}

fn manipulator(state: &mut LevelEditorState, manipulator: Manipulator) -> bool {
    if editors_own(state) {
        return false;
    }
    set_manipulator(state, manipulator);
    true
}

fn push(state: &mut LevelEditorState) -> bool {
    manipulator(state, Manipulator::Push) && tool(state, Tool::Select)
}

fn connect(state: &mut LevelEditorState) -> bool {
    let command = if state.geometry().element == Element::Edge {
        Command::InsertLoop
    } else {
        Command::Connect
    };
    run(state, command)
}

fn toggle_xray(state: &mut LevelEditorState) -> bool {
    let tool = state.geometry_mut();
    tool.xray = !tool.xray;
    true
}

shortcuts! {
    SelectVertices, "Element.Vertex", "1", |s| element(s, Element::Vertex);
    SelectEdges, "Element.Edge", "2", |s| element(s, Element::Edge);
    SelectFaces, "Element.Face", "3", |s| element(s, Element::Face);
    SelectObjects, "Element.Object", "4", |s| element(s, Element::Object);
    PushFaces, "Manipulator.Push", "q", push;
    MoveElements, "Manipulator.Move", "w", |s| manipulator(s, Manipulator::Move);
    RotateElements, "Manipulator.Rotate", "e", |s| manipulator(s, Manipulator::Rotate);
    ScaleElements, "Manipulator.Scale", "r", |s| manipulator(s, Manipulator::Scale);
    ToggleXRay, "Toggle.XRay", "x", toggle_xray;
    OpeningTool, "Tool.Opening", "d", |s| tool(s, Tool::Opening);
    CutTool, "Tool.Cut", "c", |s| tool(s, Tool::Cut);
    BlockTool, "Tool.Block", "shift-b", |s| tool(s, Tool::Block);
    PolygonTool, "Tool.Polygon", "shift-p", |s| tool(s, Tool::Polygon);
    ClipTool, "Tool.Clip", "shift-x", |s| tool(s, Tool::Clip);
    FinishPolygon, "", "enter", GeometryMode::finish_polygon;
    ConnectOrInsertLoop, "connect", "v", connect;
    Bridge, "bridge", "b", |s| run(s, Command::Bridge);
    Merge, "merge", "m", |s| run(s, Command::Merge);
    Dissolve, "dissolve", "backspace", |s| run(s, Command::Dissolve);
    FillHole, "fill_hole", "p", |s| run(s, Command::FillHole);
    HardEdge, "hard_edge", "h", |s| run(s, Command::HardEdge);
    SoftEdge, "soft_edge", "j", |s| run(s, Command::SoftEdge);
    SelectLoop, "select_loop", "l", |s| run(s, Command::SelectLoop);
    SelectRing, "select_ring", "g", |s| run(s, Command::SelectRing);
    Inset, "inset", "shift-i", |s| run(s, Command::Inset);
    ApplyAlignment, "apply_alignment", "shift-t", |s| run(s, Command::ApplyAlignment);
    Bevel, "bevel", "alt-f", |s| run(s, Command::Bevel);
    ApplyHotspot, "apply_hotspot", "alt-h", |s| run(s, Command::ApplyHotspot);
    Blockout1, "blockout-1", "alt-1", |s| run(s, Command::Blockout(1));
    Blockout2, "blockout-2", "alt-2", |s| run(s, Command::Blockout(2));
    Blockout3, "blockout-3", "alt-3", |s| run(s, Command::Blockout(3));
    Blockout4, "blockout-4", "alt-4", |s| run(s, Command::Blockout(4));
    Blockout5, "blockout-5", "alt-5", |s| run(s, Command::Blockout(5));
    Blockout6, "blockout-6", "alt-6", |s| run(s, Command::Blockout(6));
    Blockout7, "blockout-7", "alt-7", |s| run(s, Command::Blockout(7));
    Blockout8, "blockout-8", "alt-8", |s| run(s, Command::Blockout(8));
    Blockout9, "blockout-9", "alt-9", |s| run(s, Command::Blockout(9));
}

/// The key bound now to the button `shows`, as text; empty without one.
pub fn shown(shows: &str, cx: &App) -> String {
    let Some(shortcut) = SHORTCUTS.iter().find(|s| s.shows == shows) else {
        return String::new();
    };
    let action = (shortcut.action)();
    let keymap = cx.key_bindings();
    let keymap = keymap.borrow();
    // The last binding wins, so a changed key is the one shown.
    keymap
        .bindings_for_action(action.as_ref())
        .last()
        .map(|binding| {
            binding
                .keystrokes()
                .iter()
                .map(|key| key.inner().unparse())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_default_key_is_its_own() {
        let mut keys: Vec<&str> = SHORTCUTS.iter().map(|s| s.keys).collect();
        keys.sort_unstable();
        let count = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }
}

//! Every operation of the Geometry tool in one table: its name, its key, when
//! it can be used, and what it does. The panel, the context menu, the search
//! list, the keys and the assistant all go through it.

use geometry_api::MaterialEntry;
use geometry_component::{GEOMETRY_CLASS_NAME, GeometryComponent};
use geometry_kernel::{Operation, Shape, VertexId, edge_loop, edge_ring, flat_group, grow};
use rust_i18n::t;
use ui_level_editor::LevelEditorState;
use ui_level_editor::commands::{CommandResult, SceneCommand, execute_command};
use ui_level_editor::extend::ExtensionCommand;
use ui_level_editor::scene_edit::{ObjectType, SceneObjectData, Transform, components, objects};

use crate::state::{Element, Elements, GeometryStateExt as _};
use crate::target::{self, Target};
use crate::{combine, dress};

/// What an operation needs selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    Faces,
    Edges,
    Vertices,
    /// Any element.
    Any,
    /// A geometry object.
    Object,
    /// Two or more geometry objects.
    Objects,
    /// Nothing selected: it works on the whole level.
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Extrude,
    Delete,
    Inset,
    Bridge,
    Connect,
    InsertLoop,
    Merge,
    Dissolve,
    FillHole,
    Bevel,
    Thicken,
    Hollow,
    SoftMove,
    SplitToQuads,
    MirrorX,
    MirrorY,
    MirrorZ,
    Flip,
    Detach,
    Join,
    Split,
    HardEdge,
    SoftEdge,
    AutoEdge,
    SelectLoop,
    SelectRing,
    SelectFlat,
    Grow,
    Fit,
    JustifyLeft,
    JustifyCentre,
    JustifyRight,
    AlignWorld,
    Wrap,
    FollowQuads,
    RotateTexture,
    ScaleTextureUp,
    ScaleTextureDown,
    NudgeLeft,
    NudgeRight,
    NudgeUp,
    NudgeDown,
    CopyAlignment,
    ApplyAlignment,
    ReplaceMaterial,
    ApplyHotspot,
    ShuffleHotspot,
    Refit,
    ApplyScale,
    ConvexCollision,
    Blockout(u8),
}

/// The key that runs a command, as it is shown.
pub struct Entry {
    pub command: Command,
    pub id: &'static str,
    pub key: &'static str,
    pub needs: Needs,
}

const fn entry(command: Command, id: &'static str, key: &'static str, needs: Needs) -> Entry {
    Entry {
        command,
        id,
        key,
        needs,
    }
}

pub const TABLE: &[Entry] = &[
    entry(Command::Extrude, "extrude", "shift+drag", Needs::Any),
    entry(Command::Inset, "inset", "shift+i", Needs::Faces),
    entry(Command::Bevel, "bevel", "alt+f", Needs::Edges),
    entry(Command::Bridge, "bridge", "b", Needs::Faces),
    entry(Command::Connect, "connect", "v", Needs::Vertices),
    entry(Command::InsertLoop, "insert_loop", "v", Needs::Edges),
    entry(Command::Merge, "merge", "m", Needs::Vertices),
    entry(Command::Dissolve, "dissolve", "backspace", Needs::Any),
    entry(Command::FillHole, "fill_hole", "p", Needs::Object),
    entry(Command::Delete, "delete", "delete", Needs::Faces),
    entry(Command::Hollow, "hollow", "", Needs::Object),
    entry(Command::Thicken, "thicken", "", Needs::Object),
    entry(Command::SoftMove, "soft_move", "", Needs::Vertices),
    entry(Command::SplitToQuads, "split_to_quads", "", Needs::Faces),
    entry(Command::Flip, "flip", "", Needs::Faces),
    entry(Command::MirrorX, "mirror_x", "", Needs::Object),
    entry(Command::MirrorY, "mirror_y", "", Needs::Object),
    entry(Command::MirrorZ, "mirror_z", "", Needs::Object),
    entry(Command::Detach, "detach", "", Needs::Faces),
    entry(Command::Join, "join", "", Needs::Objects),
    entry(Command::Split, "split", "", Needs::Object),
    entry(Command::HardEdge, "hard_edge", "h", Needs::Edges),
    entry(Command::SoftEdge, "soft_edge", "j", Needs::Edges),
    entry(Command::AutoEdge, "auto_edge", "", Needs::Edges),
    entry(Command::SelectLoop, "select_loop", "l", Needs::Edges),
    entry(Command::SelectRing, "select_ring", "g", Needs::Edges),
    entry(Command::SelectFlat, "select_flat", "", Needs::Faces),
    entry(Command::Grow, "grow", "", Needs::Faces),
    entry(Command::Fit, "fit", "", Needs::Faces),
    entry(Command::JustifyLeft, "justify_left", "", Needs::Faces),
    entry(Command::JustifyCentre, "justify_centre", "", Needs::Faces),
    entry(Command::JustifyRight, "justify_right", "", Needs::Faces),
    entry(Command::AlignWorld, "align_world", "", Needs::Faces),
    entry(Command::Wrap, "wrap", "", Needs::Faces),
    entry(Command::FollowQuads, "follow_quads", "", Needs::Faces),
    entry(Command::RotateTexture, "rotate_texture", "", Needs::Faces),
    entry(Command::ScaleTextureUp, "scale_up", "", Needs::Faces),
    entry(Command::ScaleTextureDown, "scale_down", "", Needs::Faces),
    entry(Command::NudgeLeft, "nudge_left", "", Needs::Faces),
    entry(Command::NudgeRight, "nudge_right", "", Needs::Faces),
    entry(Command::NudgeUp, "nudge_up", "", Needs::Faces),
    entry(Command::NudgeDown, "nudge_down", "", Needs::Faces),
    entry(Command::CopyAlignment, "copy_alignment", "", Needs::Faces),
    entry(
        Command::ApplyAlignment,
        "apply_alignment",
        "shift+t",
        Needs::Faces,
    ),
    entry(
        Command::ReplaceMaterial,
        "replace_material",
        "",
        Needs::Faces,
    ),
    entry(
        Command::ApplyHotspot,
        "apply_hotspot",
        "alt+h",
        Needs::Faces,
    ),
    entry(Command::ShuffleHotspot, "shuffle_hotspot", "", Needs::Faces),
    entry(Command::Refit, "refit", "", Needs::Nothing),
    entry(Command::ApplyScale, "apply_scale", "", Needs::Object),
    entry(
        Command::ConvexCollision,
        "convex_collision",
        "",
        Needs::Object,
    ),
];

pub fn entry_for(command: Command) -> Option<&'static Entry> {
    TABLE.iter().find(|e| e.command == command)
}

pub fn label(id: &str) -> String {
    crate::text(format!("Geometry.Command.{id}"))
}

/// The name a new object of `kind` gets.
pub fn label_name(kind: &str) -> String {
    crate::text(format!("Geometry.Name.{kind}"))
}

/// How much is selected, for whether an operation can run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub faces: bool,
    pub edges: bool,
    pub vertices: bool,
    /// Geometry objects.
    pub objects: usize,
}

impl Selected {
    pub fn of(state: &LevelEditorState) -> Self {
        let tool = state.geometry();
        let any = |f: &dyn Fn(&Elements) -> bool| tool.selection.values().any(f);
        Self {
            faces: any(&|e| !e.faces.is_empty()),
            edges: any(&|e| !e.edges.is_empty()),
            vertices: any(&|e| !e.vertices.is_empty()),
            objects: target::selected(state).len(),
        }
    }

    pub fn fits(&self, needs: Needs) -> bool {
        match needs {
            Needs::Faces => self.faces,
            Needs::Edges => self.edges,
            Needs::Vertices => self.vertices,
            Needs::Any => self.faces || self.edges || self.vertices,
            Needs::Object => self.objects > 0,
            Needs::Objects => self.objects > 1,
            Needs::Nothing => true,
        }
    }
}

/// Why `entry` cannot be used now; `None` when it can.
pub fn unavailable(state: &LevelEditorState, entry: &Entry) -> Option<String> {
    reason(Selected::of(state), entry.needs)
}

fn reason(selected: Selected, needs: Needs) -> Option<String> {
    (!selected.fits(needs)).then(|| {
        match needs {
            Needs::Faces => t!("Geometry.Needs.Faces"),
            Needs::Edges => t!("Geometry.Needs.Edges"),
            Needs::Vertices => t!("Geometry.Needs.Vertices"),
            Needs::Any => t!("Geometry.Needs.Any"),
            Needs::Object => t!("Geometry.Needs.Object"),
            Needs::Objects => t!("Geometry.Needs.Objects"),
            Needs::Nothing => unreachable!("nothing is never missing"),
        }
        .to_string()
    })
}

fn record(state: &mut LevelEditorState, result: Result<(), String>) {
    let tool = state.geometry_mut();
    match result {
        Ok(()) => {
            tool.message = None;
            tool.faults.clear();
        }
        Err(message) => tool.message = Some(message),
    }
}

/// Runs `command` on the selection and shows why if it was refused.
pub fn run(state: &mut LevelEditorState, command: Command) {
    let looks = matches!(
        command,
        Command::SelectLoop
            | Command::SelectRing
            | Command::SelectFlat
            | Command::Grow
            | Command::CopyAlignment
    );
    let chosen = state.scene.selected_objects();
    if !looks && crate::shared::hold_back(state, &chosen) {
        return;
    }
    let result = run_inner(state, command);
    record(state, result);
}

/// The elements of one object, and the faces its refusal named.
fn apply_to(state: &mut LevelEditorState, id: &str, op: &Operation) -> Result<(), String> {
    match target::edit(state, id, op) {
        Ok(_) => Ok(()),
        Err(refusal) => {
            state.geometry_mut().faults =
                refusal.faces.iter().map(|&f| (id.to_string(), f)).collect();
            Err(refusal.to_string())
        }
    }
}

/// An object to add: its name, shape, place and parent.
pub struct NewShape {
    pub name: String,
    pub component: GeometryComponent,
    pub transform: Transform,
    pub parent: Option<String>,
}

/// What one write changed, by object id.
#[derive(Debug, Default)]
pub struct Written {
    pub changed: Vec<String>,
    pub made: Vec<String>,
    pub removed: Vec<String>,
}

/// Several shapes written, added and removed as one undo step.
#[derive(Default)]
pub struct Shapes {
    pub writes: Vec<(String, GeometryComponent)>,
    pub add: Vec<NewShape>,
    pub remove: Vec<String>,
    /// Objects whose own scale changes with their shape.
    pub scales: Vec<(String, [f32; 3])>,
    /// Select what is added, as a button does. A tool leaves the selection.
    pub select_added: bool,
}

/// Why a step that changed nothing changed nothing.
const NOTHING_CHANGED: &str = "Nothing changed";

struct WriteShapes {
    label: String,
    shapes: Shapes,
}

impl ExtensionCommand for WriteShapes {
    fn label(&self) -> String {
        self.label.clone()
    }

    // An object that goes takes what is under it, so the capture names the
    // top one: a restore then brings a parent back before its children.
    fn scope(&self, world: &pulsar_scenedb::World) -> Vec<String> {
        self.shapes
            .writes
            .iter()
            .map(|(id, _)| id.clone())
            .chain(objects::top_level(world, &self.shapes.remove))
            .collect()
    }

    // Writes the world directly: a command run from here would record an undo
    // step of its own beside this one.
    fn apply(self: Box<Self>, state: &mut LevelEditorState) -> CommandResult {
        let shapes = self.shapes;
        let mut ids: Vec<String> = Vec::new();
        {
            let mut world = state.scene.world_mut();
            // Added first: a shape that cannot be added leaves the others as
            // they are, so a detach never loses the faces it takes.
            for new in shapes.add {
                let data = SceneObjectData {
                    id: String::new(),
                    name: new.name,
                    object_type: ObjectType::Empty,
                    transform: new.transform,
                    visible: true,
                    locked: false,
                    parent: None,
                    children: vec![],
                    scene_path: String::new(),
                    props: Default::default(),
                    component_instances: None,
                };
                let id = objects::add_object(&mut world, data, new.parent);
                if id.is_empty() {
                    for added in &ids {
                        objects::remove_object(&mut world, added);
                    }
                    return CommandResult::noop("The new object could not be added");
                }
                components::add_component_value(
                    &mut world,
                    &id,
                    GEOMETRY_CLASS_NAME,
                    Some(Box::new(new.component)),
                );
                ids.push(id);
            }
            if shapes.select_added
                && let Some(last) = ids.last()
            {
                objects::select_object(&mut world, Some(last));
            }
            for (id, component) in shapes.writes {
                let Some(instance) = target::component_index(&world, &id)
                    .and_then(|index| components::instance_at(&world, &id, index))
                else {
                    continue;
                };
                let Some(mut slot) = world.get_mut::<GeometryComponent>(instance) else {
                    continue;
                };
                if slot.geometry != component.geometry
                    || slot.materials != component.materials
                    || slot.shape != component.shape
                    || slot.convex != component.convex
                {
                    *slot = component;
                    ids.push(id);
                }
            }
            for (id, scale) in shapes.scales {
                objects::set_transform(&world, &id, None, None, Some(scale));
            }
            let mut selected = objects::selected_object_ids(&world);
            let before = selected.len();
            for id in objects::top_level(&world, &shapes.remove) {
                objects::remove_object(&mut world, &id);
            }
            // One that was under another went with it.
            for id in shapes.remove {
                if objects::get_object(&world, &id).is_none() {
                    selected.retain(|s| *s != id);
                    ids.push(id);
                }
            }
            if selected.len() != before {
                objects::select_objects(&mut world, &selected);
            }
        }
        if !ids.is_empty() {
            state.scene.bump_revision(true);
        }
        CommandResult {
            changed: !ids.is_empty(),
            affected_ids: ids,
            no_op_reason: NOTHING_CHANGED,
        }
    }

    fn describe(&self) -> String {
        format!("geometry: {}", self.label)
    }
}

/// Writes `shapes` as one undo step named `label`.
pub fn write_all(
    state: &mut LevelEditorState,
    label: &str,
    shapes: Shapes,
) -> Result<Written, String> {
    if shapes.writes.is_empty() && shapes.add.is_empty() && shapes.remove.is_empty() {
        return Ok(Written::default());
    }
    let writes: Vec<String> = shapes.writes.iter().map(|(id, _)| id.clone()).collect();
    let remove = shapes.remove.clone();
    let result = execute_command(
        state,
        SceneCommand::Extension(Box::new(WriteShapes {
            label: label.to_string(),
            shapes,
        })),
    );
    if !result.changed && result.no_op_reason != NOTHING_CHANGED {
        return Err(result.no_op_reason.to_string());
    }
    let mut written = Written::default();
    for id in result.affected_ids {
        if writes.contains(&id) {
            written.changed.push(id);
        } else if remove.contains(&id) {
            written.removed.push(id);
        } else {
            written.made.push(id);
        }
    }
    Ok(written)
}

/// Writes several components and adds objects as one undo step named by the
/// command `label`, selecting what it adds.
pub fn write_components(
    state: &mut LevelEditorState,
    label_id: &str,
    writes: Vec<(String, GeometryComponent)>,
    add: Vec<(String, GeometryComponent, [f64; 3], [f32; 3])>,
) -> Result<(), String> {
    let add = add
        .into_iter()
        .map(|(name, component, position, rotation)| NewShape {
            name,
            component,
            transform: Transform {
                position,
                rotation,
                scale: [1.0; 3],
            },
            parent: None,
        })
        .collect();
    let shapes = Shapes {
        writes,
        add,
        select_added: true,
        ..Shapes::default()
    };
    write_all(state, &label(label_id), shapes).map(|_| ())
}

/// The edges of a selection, or of the selected faces.
fn edges_of(shape: &Shape, elements: &Elements) -> Vec<(VertexId, VertexId)> {
    if !elements.edges.is_empty() {
        return elements.edges.iter().copied().collect();
    }
    elements
        .faces
        .iter()
        .filter_map(|f| shape.faces().get(f))
        .flat_map(|f| f.edges())
        .collect()
}

fn vertices_of(shape: &Shape, elements: &Elements) -> Vec<VertexId> {
    let mut set: std::collections::BTreeSet<VertexId> = elements.vertices.clone();
    set.extend(elements.edges.iter().flat_map(|&(a, b)| [a, b]));
    for f in &elements.faces {
        if let Some(face) = shape.faces().get(f) {
            set.extend(face.loops().flatten().copied());
        }
    }
    set.into_iter().collect()
}

fn run_inner(state: &mut LevelEditorState, command: Command) -> Result<(), String> {
    if let Some(entry) = entry_for(command)
        && let Some(reason) = unavailable(state, entry)
    {
        return Err(reason);
    }
    let tool = state.geometry();
    let numbers = tool.numbers.clone();
    match command {
        Command::Join => return join(state),
        Command::Detach => return detach(state),
        Command::Split => return split(state),
        Command::SelectLoop | Command::SelectRing | Command::SelectFlat | Command::Grow => {
            select_more(state, command);
            return Ok(());
        }
        Command::CopyAlignment => {
            copy(state);
            return Ok(());
        }
        Command::ShuffleHotspot => {
            state.geometry_mut().seed = tool.seed.wrapping_add(1);
            return run_inner(state, Command::ApplyHotspot);
        }
        Command::ApplyHotspot => return crate::hotspots::apply_selected(state),
        Command::Refit => return crate::hotspots::refit_level(state),
        Command::ApplyScale => {
            let targets = target::selected(state);
            return combine::apply_scale(state, &targets).map(|_| ());
        }
        Command::ConvexCollision => {
            let writes = target::selected(state)
                .into_iter()
                .filter(|t| !t.locked && !t.component.convex)
                .map(|t| {
                    let mut component = t.component;
                    component.convex = true;
                    (t.id, component)
                })
                .collect();
            return write_components(state, "convex_collision", writes, Vec::new());
        }
        _ => {}
    }
    // The selection, or for a whole-object operation every selected shape.
    let mut work: Vec<(Target, Elements)> = Vec::new();
    let needs = entry_for(command).map_or(Needs::Faces, |e| e.needs);
    for target in target::selected(state) {
        let elements = tool.selection.get(&target.id).cloned().unwrap_or_default();
        if needs == Needs::Object || !elements.is_empty() {
            work.push((target, elements));
        }
    }
    if let Command::Blockout(n) = command {
        return assign_material(state, &MaterialEntry::blockout(n as usize));
    }
    if let Command::ReplaceMaterial = command {
        return replace_material(state);
    }
    for (target, elements) in work {
        if target.locked {
            continue;
        }
        let id = target.id.clone();
        let faces: Vec<_> = elements
            .faces
            .iter()
            .copied()
            .filter(|f| target.shape.faces().contains_key(f))
            .collect();
        let edges = edges_of(&target.shape, &elements);
        let vertices = vertices_of(&target.shape, &elements);
        let op = match command {
            Command::Extrude if !faces.is_empty() => {
                let n = faces
                    .first()
                    .and_then(|&f| crate::pick::face_normal(&target, f))
                    .unwrap_or(glam::Vec3::Y)
                    * numbers.extrude;
                Operation::ExtrudeFaces {
                    faces,
                    offset: n.to_array(),
                }
            }
            Command::Extrude => Operation::ExtrudeEdges {
                edges,
                offset: [0.0, numbers.extrude, 0.0],
            },
            Command::Delete => Operation::DeleteFaces { faces },
            Command::Inset => Operation::Inset {
                faces,
                distance: numbers.inset,
            },
            Command::Bevel => Operation::Bevel {
                edges,
                width: numbers.bevel,
            },
            Command::Bridge => {
                let [a, b] = faces[..] else {
                    return Err(t!("Geometry.Needs.TwoFaces").to_string());
                };
                Operation::Bridge { a, b }
            }
            Command::Connect => {
                let [a, b] = vertices[..] else {
                    return Err(t!("Geometry.Needs.TwoVertices").to_string());
                };
                Operation::Connect { a, b }
            }
            Command::InsertLoop => {
                let Some(&edge) = elements.edges.iter().next() else {
                    continue;
                };
                Operation::InsertLoop { edge, at: 0.5 }
            }
            Command::Merge => Operation::Merge { vertices },
            Command::Dissolve if !elements.edges.is_empty() => Operation::DissolveEdges { edges },
            Command::Dissolve if !elements.vertices.is_empty() => {
                Operation::DissolveVertices { vertices }
            }
            Command::Dissolve => Operation::DissolveEdges { edges },
            Command::FillHole => Operation::FillHole {
                edges: elements.edges.iter().copied().collect(),
            },
            Command::Thicken => Operation::Thicken {
                distance: numbers.thicken,
            },
            Command::Hollow => Operation::Hollow {
                thickness: numbers.hollow,
            },
            Command::SoftMove => {
                state.geometry_mut().soft = !tool.soft;
                return Ok(());
            }
            Command::SplitToQuads => Operation::SplitToQuads { faces },
            Command::Flip => Operation::Flip { faces },
            Command::MirrorX | Command::MirrorY | Command::MirrorZ => Operation::Mirror {
                axis: match command {
                    Command::MirrorX => 0,
                    Command::MirrorY => 1,
                    _ => 2,
                },
                pivot: 0.0,
            },
            Command::HardEdge | Command::SoftEdge | Command::AutoEdge => Operation::SetEdges {
                edges,
                hard: match command {
                    Command::HardEdge => Some(true),
                    Command::SoftEdge => Some(false),
                    _ => None,
                },
            },
            _ => {
                texture(state, &target, &faces, command)?;
                continue;
            }
        };
        apply_to(state, &id, &op)?;
        // The elements an edit removed are no longer selected.
        prune_selection(state);
    }
    Ok(())
}

/// Drops selected elements their shape no longer has.
pub fn prune_selection(state: &mut LevelEditorState) {
    let mut selection = state.geometry().selection;
    selection.retain(|id, elements| {
        let Some(target) = target::find(state, id) else {
            return false;
        };
        let edges: std::collections::BTreeSet<_> = target
            .shape
            .faces()
            .values()
            .flat_map(|f| f.edges())
            .collect();
        elements
            .faces
            .retain(|f| target.shape.faces().contains_key(f));
        elements
            .vertices
            .retain(|v| target.shape.vertices().contains_key(v));
        elements
            .edges
            .retain(|&(a, b)| edges.contains(&(a, b)) || edges.contains(&(b, a)));
        !elements.is_empty()
    });
    state.geometry_mut().selection = selection;
}

fn texture(
    state: &mut LevelEditorState,
    target: &Target,
    faces: &[geometry_kernel::FaceId],
    command: Command,
) -> Result<(), String> {
    let tool = state.geometry();
    let (next, _) = dress::textured(
        target,
        faces,
        command,
        tool.copied,
        tool.copied_material.as_ref(),
    )?;
    target::write(state, &target.id, next);
    Ok(())
}

/// Puts `entry` on the selected faces (whole shapes when only the object is
/// selected), as one undo step.
pub fn assign_material(state: &mut LevelEditorState, entry: &MaterialEntry) -> Result<(), String> {
    let tool = state.geometry();
    let mut writes = Vec::new();
    for target in target::selected(state) {
        let faces: Vec<_> = match tool.selection.get(&target.id) {
            Some(e) if !e.faces.is_empty() => e.faces.iter().copied().collect(),
            _ if tool.element == Element::Object => target.shape.faces().keys().copied().collect(),
            _ => continue,
        };
        let component = dress::with_material(&target, &faces, entry)?;
        writes.push((target.id, component));
    }
    if writes.is_empty() {
        return Err(t!("Geometry.Needs.Faces").to_string());
    }
    write_labelled(state, &t!("Geometry.Command.material"), writes)
}

fn write_labelled(
    state: &mut LevelEditorState,
    label: &str,
    writes: Vec<(String, GeometryComponent)>,
) -> Result<(), String> {
    let shapes = Shapes {
        writes,
        ..Shapes::default()
    };
    write_all(state, label, shapes).map(|_| ())
}

/// Replaces the material of the first selected face with the copied one, over
/// the selected objects, or over the whole level when nothing else is.
fn replace_material(state: &mut LevelEditorState) -> Result<(), String> {
    let tool = state.geometry();
    let with = tool
        .copied_material
        .clone()
        .ok_or_else(|| t!("Geometry.Needs.Copied").to_string())?;
    let from = tool
        .selection
        .iter()
        .find_map(|(id, e)| {
            let target = target::find(state, id)?;
            let face = target.shape.faces().get(e.faces.iter().next()?)?.material;
            target.materials().get(face as usize).cloned()
        })
        .ok_or_else(|| t!("Geometry.Needs.Faces").to_string())?;
    let chosen = target::selected(state);
    let targets = if chosen.len() > 1 {
        chosen
    } else {
        target::all(state)
    };
    let writes = dress::replaced(&targets, &from.material, &with);
    write_labelled(state, &t!("Geometry.Command.replace_material"), writes)
}

fn copy(state: &mut LevelEditorState) {
    let tool = state.geometry();
    let Some((target, face)) = tool.selection.iter().find_map(|(id, e)| {
        let target = target::find(state, id)?;
        let face = *e.faces.iter().next()?;
        Some((target, face))
    }) else {
        return;
    };
    let Some(f) = target.shape.faces().get(&face) else {
        return;
    };
    let alignment = f.alignment;
    let material = target.materials().get(f.material as usize).cloned();
    let tool = state.geometry_mut();
    tool.copied = alignment;
    tool.copied_material = material;
}

fn select_more(state: &mut LevelEditorState, command: Command) {
    let mut selection = state.geometry().selection;
    for (id, elements) in &mut selection {
        let Some(target) = target::find(state, id) else {
            continue;
        };
        match command {
            Command::SelectLoop | Command::SelectRing => {
                let start: Vec<_> = elements.edges.iter().copied().collect();
                for edge in start {
                    let more = if command == Command::SelectLoop {
                        edge_loop(&target.shape, edge)
                    } else {
                        edge_ring(&target.shape, edge)
                    };
                    elements
                        .edges
                        .extend(more.into_iter().map(|(a, b)| (a.min(b), a.max(b))));
                }
            }
            Command::SelectFlat => {
                let start: Vec<_> = elements.faces.iter().copied().collect();
                for face in start {
                    elements.faces.extend(flat_group(&target.shape, face, 1.0));
                }
            }
            _ => {
                let start: Vec<_> = elements.faces.iter().copied().collect();
                elements.faces.extend(grow(&target.shape, &start));
            }
        }
    }
    state.geometry_mut().selection = selection;
}

fn join(state: &mut LevelEditorState) -> Result<(), String> {
    let targets = target::selected(state);
    combine::join(state, &targets)?;
    state.geometry_mut().selection.clear();
    Ok(())
}

fn detach(state: &mut LevelEditorState) -> Result<(), String> {
    let tool = state.geometry();
    let (target, faces) = tool
        .selection
        .iter()
        .find_map(|(id, e)| {
            (!e.faces.is_empty()).then(|| {
                target::find(state, id).map(|t| (t, e.faces.iter().copied().collect::<Vec<_>>()))
            })?
        })
        .ok_or_else(|| t!("Geometry.Needs.Faces").to_string())?;
    combine::detach(state, &target, &faces, true)?;
    state.geometry_mut().selection.clear();
    Ok(())
}

fn split(state: &mut LevelEditorState) -> Result<(), String> {
    let target = target::selected(state)
        .into_iter()
        .next()
        .ok_or_else(|| t!("Geometry.Needs.Object").to_string())?;
    combine::split(state, &target, true)?;
    state.geometry_mut().selection.clear();
    Ok(())
}

#[cfg(test)]
mod fit_tests {
    use super::*;

    #[test]
    fn operations_follow_the_selection() {
        let fitting = |selected: Selected| -> Vec<&str> {
            TABLE
                .iter()
                .filter(|e| selected.fits(e.needs))
                .map(|e| e.id)
                .collect()
        };
        let nothing = fitting(Selected::default());
        assert_eq!(nothing, ["refit"]);
        let faces = fitting(Selected {
            faces: true,
            objects: 1,
            ..Default::default()
        });
        assert!(faces.contains(&"inset") && faces.contains(&"hollow"));
        assert!(!faces.contains(&"bevel") && !faces.contains(&"join"));
        let two = fitting(Selected {
            objects: 2,
            ..Default::default()
        });
        assert!(two.contains(&"join") && !two.contains(&"extrude"));
    }
}

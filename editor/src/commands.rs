//! Every operation of the Geometry tool in one table: its name, its key, when
//! it can be used, and what it does. The panel, the context menu, the search
//! list, the keys and the assistant all go through it.

use geometry_api::{MaterialEntry, format_materials, slot_of};
use geometry_component::GeometryComponent;
use geometry_kernel::{
    Operation, Shape, VertexId, align_to_world, apply, edge_loop, edge_ring, fit, flat_group,
    follow, grow, justify, nudge, rotate_uv, scale_uv, wrap,
};
use rust_i18n::t;
use ui_level_editor::LevelEditorState;
use ui_level_editor::commands::{CommandResult, SceneCommand, execute_command};
use ui_level_editor::extend::ExtensionCommand;

use crate::state::{Element, Elements, GeometryStateExt as _};
use crate::target::{self, Target};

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
        Ok(()) => Ok(()),
        Err(refusal) => {
            state.geometry_mut().faults =
                refusal.faces.iter().map(|&f| (id.to_string(), f)).collect();
            Err(refusal.to_string())
        }
    }
}

/// Edits several shapes and writes them in one undo step.
struct WriteShapes {
    label: String,
    writes: Vec<(String, GeometryComponent)>,
    add: Vec<(String, GeometryComponent, [f64; 3], [f32; 3])>,
    remove: Vec<String>,
    /// Objects whose own scale changes with their shape.
    scales: Vec<(String, [f32; 3])>,
}

impl ExtensionCommand for WriteShapes {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn scope(&self, _world: &pulsar_scenedb::World) -> Vec<String> {
        self.writes
            .iter()
            .map(|(id, _)| id.clone())
            .chain(self.remove.iter().cloned())
            .collect()
    }

    fn apply(self: Box<Self>, state: &mut LevelEditorState) -> CommandResult {
        let mut ids = Vec::new();
        for (id, component) in self.writes {
            if target::write(state, &id, component) {
                ids.push(id);
            }
        }
        for (name, component, position, rotation) in self.add {
            ids.extend(target::create(state, &name, component, position, rotation).affected_ids);
        }
        for (id, scale) in self.scales {
            execute_command(
                state,
                SceneCommand::SetTransform {
                    id,
                    position: None,
                    rotation: None,
                    scale: Some(scale),
                },
            );
        }
        for id in self.remove {
            ids.extend(execute_command(state, SceneCommand::RemoveObject { id }).affected_ids);
        }
        CommandResult {
            changed: !ids.is_empty(),
            affected_ids: ids,
            no_op_reason: "Nothing changed",
        }
    }

    fn describe(&self) -> String {
        format!("geometry: {}", self.label)
    }
}

fn write_all(
    state: &mut LevelEditorState,
    label: &str,
    writes: Vec<(String, GeometryComponent)>,
    add: Vec<(String, GeometryComponent, [f64; 3], [f32; 3])>,
    remove: Vec<String>,
) {
    if writes.is_empty() && add.is_empty() && remove.is_empty() {
        return;
    }
    execute_command(
        state,
        SceneCommand::Extension(Box::new(WriteShapes {
            label: label.to_string(),
            writes,
            add,
            remove,
            scales: Vec::new(),
        })),
    );
}

/// Writes several components and adds objects as one undo step named by the
/// command `label`.
pub fn write_components(
    state: &mut LevelEditorState,
    label_id: &str,
    writes: Vec<(String, GeometryComponent)>,
    add: Vec<(String, GeometryComponent, [f64; 3], [f32; 3])>,
) {
    write_all(state, &label(label_id), writes, add, Vec::new());
}

/// Takes the size the object is shown at, a scaled parent's included, into the
/// corners, and scales the object back so that it is shown the same and a
/// metre of the shape is a metre.
fn apply_scale(state: &mut LevelEditorState) -> Result<(), String> {
    let mut writes = Vec::new();
    let mut scales = Vec::new();
    for target in target::selected(state) {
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
        writes.push((
            target.id.clone(),
            target::with_shape(&target.component, &shape)?,
        ));
        scales.push((target.id, std::array::from_fn(|i| own[i] / shown[i] as f32)));
    }
    if writes.is_empty() {
        return Ok(());
    }
    execute_command(
        state,
        SceneCommand::Extension(Box::new(WriteShapes {
            label: label("apply_scale"),
            writes,
            add: Vec::new(),
            remove: Vec::new(),
            scales,
        })),
    );
    Ok(())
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
        Command::ApplyScale => return apply_scale(state),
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
            write_components(state, "convex_collision", writes, Vec::new());
            return Ok(());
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
    let mut shape = (*target.shape).clone();
    let copied = state.geometry().copied;
    let step = 0.25;
    match command {
        Command::Wrap => {
            for pair in faces.windows(2) {
                wrap(&mut shape, pair[0], pair[1]);
            }
        }
        Command::FollowQuads => {
            if let Some(&first) = faces.first() {
                follow(&mut shape, first, faces);
            }
        }
        _ => {
            for &face in faces {
                match command {
                    Command::Fit => fit(&mut shape, face, [1.0, 1.0]),
                    Command::JustifyLeft => justify(&mut shape, face, Some(0.0), None),
                    Command::JustifyCentre => justify(&mut shape, face, Some(0.5), Some(0.5)),
                    Command::JustifyRight => justify(&mut shape, face, Some(1.0), None),
                    Command::AlignWorld => align_to_world(&mut shape, face),
                    Command::RotateTexture => rotate_uv(&mut shape, face, 90.0),
                    Command::ScaleTextureUp => scale_uv(&mut shape, face, [2.0, 2.0]),
                    Command::ScaleTextureDown => scale_uv(&mut shape, face, [0.5, 0.5]),
                    Command::NudgeLeft => nudge(&mut shape, face, [-step, 0.0]),
                    Command::NudgeRight => nudge(&mut shape, face, [step, 0.0]),
                    Command::NudgeUp => nudge(&mut shape, face, [0.0, -step]),
                    Command::NudgeDown => nudge(&mut shape, face, [0.0, step]),
                    Command::ApplyAlignment => shape.set_alignment(face, copied),
                    _ => false,
                };
            }
        }
    }
    let mut next = target::with_shape(&target.component, &shape)?;
    // Only the textures changed, so the primitive's numbers still hold.
    next.shape.clone_from(&target.component.shape);
    if command == Command::ApplyAlignment
        && let Some(entry) = state.geometry().copied_material
    {
        set_face_material(&mut next, &mut shape, faces, &entry)?;
    }
    target::write(state, &target.id, next);
    Ok(())
}

/// Gives `faces` the material, adding its slot if the shape has none.
fn set_face_material(
    component: &mut GeometryComponent,
    shape: &mut Shape,
    faces: &[geometry_kernel::FaceId],
    entry: &MaterialEntry,
) -> Result<(), String> {
    let mut list = component.material_entries();
    let slot = slot_of(&mut list, entry);
    let next = apply(
        shape,
        &Operation::SetMaterial {
            faces: faces.to_vec(),
            material: slot,
        },
    )
    .map_err(|e| e.to_string())?
    .shape;
    *shape = next;
    component.geometry = shape.save().map_err(|e| e.to_string())?;
    component.materials = format_materials(&list);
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
        let mut component = target.component.clone();
        let mut shape = (*target.shape).clone();
        set_face_material(&mut component, &mut shape, &faces, entry)?;
        writes.push((target.id, component));
    }
    if writes.is_empty() {
        return Err(t!("Geometry.Needs.Faces").to_string());
    }
    write_all(
        state,
        &t!("Geometry.Command.material"),
        writes,
        Vec::new(),
        Vec::new(),
    );
    Ok(())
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
    let writes: Vec<_> = targets
        .into_iter()
        .filter_map(|target| {
            let mut list = target.materials();
            let mut found = false;
            for entry in &mut list {
                if entry.material == from.material {
                    *entry = with.clone();
                    found = true;
                }
            }
            found.then(|| {
                let mut component = target.component.clone();
                component.materials = format_materials(&list);
                (target.id, component)
            })
        })
        .collect();
    write_all(
        state,
        &t!("Geometry.Command.replace_material"),
        writes,
        Vec::new(),
        Vec::new(),
    );
    Ok(())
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
    let [first, rest @ ..] = &targets[..] else {
        return Err(t!("Geometry.Needs.Objects").to_string());
    };
    let mut shape = (*first.shape).clone();
    let mut materials = first.materials();
    for other in rest {
        // The other shape in the first's space.
        let into = first.matrix.inverse() * other.matrix;
        let mut moved = (*other.shape).clone();
        let slots: Vec<u16> = other
            .materials()
            .iter()
            .map(|m| slot_of(&mut materials, m))
            .collect();
        moved = moved.placed(into.to_cols_array_2d(), &slots);
        shape.join(&moved);
    }
    shape.validate().map_err(|e| e.to_string())?;
    let mut component = target::with_shape(&first.component, &shape)?;
    component.materials = format_materials(&materials);
    let remove = rest.iter().map(|t| t.id.clone()).collect();
    write_all(
        state,
        &t!("Geometry.Command.join"),
        vec![(first.id.clone(), component)],
        Vec::new(),
        remove,
    );
    state.geometry_mut().selection.clear();
    Ok(())
}

/// Takes `faces` of `target` into a new object standing where it does.
fn take_out(
    state: &mut LevelEditorState,
    target: &Target,
    faces: &[geometry_kernel::FaceId],
    label: &str,
) -> Result<(), String> {
    let (rest, taken) = target.shape.detach(faces);
    if rest.faces().is_empty() || taken.faces().is_empty() {
        return Err(t!("Geometry.Needs.SomeFaces").to_string());
    }
    let kept = target::with_shape(&target.component, &rest)?;
    let new = target::with_shape(&target.component, &taken)?;
    let world = state.scene.world();
    let object = ui_level_editor::scene_edit::objects::get_all_objects(&world)
        .into_iter()
        .find(|o| o.id == target.id);
    drop(world);
    let object = object.ok_or_else(|| t!("Geometry.Needs.Object").to_string())?;
    write_all(
        state,
        label,
        vec![(target.id.clone(), kept)],
        vec![(
            format!("{} part", object.name),
            new,
            object.transform.position,
            object.transform.rotation,
        )],
        Vec::new(),
    );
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
    take_out(state, &target, &faces, &t!("Geometry.Command.detach"))?;
    state.geometry_mut().selection.clear();
    Ok(())
}

/// Halves a shape that is getting full, by where its faces are along its
/// longest side.
fn split(state: &mut LevelEditorState) -> Result<(), String> {
    let target = target::selected(state)
        .into_iter()
        .next()
        .ok_or_else(|| t!("Geometry.Needs.Object").to_string())?;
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
    take_out(state, &target, &half, &t!("Geometry.Command.split"))?;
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

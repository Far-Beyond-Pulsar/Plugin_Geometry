//! The assistant's geometry tools: the same shapes and the same operations the
//! tool mode uses. Each call that changes the level is one undo step.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use engine_fs::project_path::{Access, in_project};
use geometry_api::{BLOCKOUT_PREFIX, MaterialEntry};
use geometry_component::GeometryComponent;
use geometry_kernel::{Alignment, FaceId, Opening, Operation, Primitive};
use helio_mats::asset::SHADER_GRAPH_FILE;
use serde::Deserialize;
use serde_json::{Value, json};
use tool_registry::ToolContext;
use tool_registry_macros::tool;
use ui_level_editor::ai_tools::{edit_scene, open_scene};
use ui_level_editor::{LevelEditorState, scene_edit};

use crate::commands::{self, Command, NewShape, Shapes, Written};
use crate::target::{self, Target};
use crate::{combine, dress, export, hotspots, sweep};

fn summary(target: &Target) -> Value {
    json!({
        "id": target.id,
        "faces": target.shape.faces().len(),
        "vertices": target.shape.vertices().len(),
        "closed": target.shape.is_closed(),
        "collision": format!("{:?}", target.component.collision),
        "materials": target.materials().into_iter().map(|m| m.material).collect::<Vec<_>>(),
    })
}

fn described(target: &Target) -> Value {
    let mut value = summary(target);
    value["corners"] = target
        .shape
        .vertices()
        .iter()
        .map(|(id, p)| json!({ "id": id.0, "position": p }))
        .collect();
    value["face_list"] = target
        .shape
        .faces()
        .iter()
        .map(|(id, f)| {
            json!({
                "id": id.0,
                "outline": f.outline.iter().map(|v| v.0).collect::<Vec<_>>(),
                "material": f.material,
                "alignment": f.alignment,
            })
        })
        .collect();
    value
}

/// The object `id` for a change: it must be a geometry object of this level and
/// not locked.
fn changeable(state: &LevelEditorState, id: &str) -> Result<Target> {
    let target = target::find(state, id).ok_or_else(|| anyhow!("No geometry object '{id}'"))?;
    if target.locked {
        bail!("The object '{id}' is locked");
    }
    if target::in_sublevel(state, &target) {
        bail!("'{id}' is a sublevel's object; open that level to change it");
    }
    Ok(target)
}

/// Every geometry object a change over the whole level works on.
fn all_of_level(state: &LevelEditorState) -> Vec<Target> {
    target::all(state)
        .into_iter()
        .filter(|t| !t.locked && !target::in_sublevel(state, t))
        .collect()
}

/// [`changeable`] for several objects, each named once, in the order given.
fn all_changeable(state: &LevelEditorState, ids: &[String]) -> Result<Vec<Target>> {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            bail!("'{id}' is named twice");
        }
    }
    ids.iter().map(|id| changeable(state, id)).collect()
}

fn known_faces(target: &Target, faces: &[FaceId]) -> Result<()> {
    if let Some(face) = faces.iter().find(|f| !target.shape.faces().contains_key(f)) {
        bail!("'{}' has no face {}", target.id, face.0);
    }
    Ok(())
}

fn written(result: Result<Written, String>) -> Result<Value> {
    let written = result.map_err(|e| anyhow!(e))?;
    Ok(json!({
        "changed": written.changed,
        "made": written.made,
        "removed": written.removed,
    }))
}

/// List the level's geometry objects.
#[tool(category = "level_editor", effect = "read_only")]
pub fn level_editor_list_geometry(ctx: &ToolContext) -> Result<Value> {
    let state_arc = open_scene(ctx)?;
    let state = state_arc.read();
    Ok(target::all(&state).iter().map(summary).collect())
}

/// The corners, faces and materials of one geometry object, with the ids that
/// operations take. A face's "material" is an index into "materials", and its
/// "alignment" is how its texture lies (null: in metres from the object's
/// origin). Positions are in the object's space, in metres.
///
/// # Arguments
/// * `id` - The object's id.
#[tool(category = "level_editor", effect = "read_only")]
pub fn level_editor_get_geometry(ctx: &ToolContext, id: String) -> Result<Value> {
    let state_arc = open_scene(ctx)?;
    let state = state_arc.read();
    let target = target::find(&state, &id).ok_or_else(|| anyhow!("No geometry object '{id}'"))?;
    Ok(described(&target))
}

/// Add a geometry object.
///
/// # Arguments
/// * `shape` - One of {"kind":"block","size":[x,y,z]},
///   {"kind":"stairs","width":..,"height":..,"depth":..,"steps":..},
///   {"kind":"ramp","width":..,"height":..,"depth":..},
///   {"kind":"cylinder","radius":..,"height":..,"sides":..},
///   {"kind":"arch","width":..,"height":..,"depth":..,"opening_width":..,"opening_height":..,"segments":..},
///   {"kind":"prism","points":[[x,z],..],"height":..}.
/// * `position` - Where the middle of its base goes.
/// * `name` - The object's name.
#[tool(category = "level_editor", effect = "writes")]
pub fn level_editor_create_geometry(
    ctx: &ToolContext,
    shape: Value,
    position: Option<[f64; 3]>,
    name: Option<String>,
) -> Result<Value> {
    let primitive: Primitive = serde_json::from_value(shape)?;
    let component = GeometryComponent::from_primitive(&primitive).map_err(|e| anyhow!(e))?;
    let state_arc = edit_scene(ctx)?;
    let mut state = state_arc.write();
    let name = name.unwrap_or_else(|| "Geometry".to_string());
    let result = target::create(
        &mut state,
        &name,
        component,
        position.unwrap_or_default(),
        [0.0; 3],
    );
    Ok(json!({ "ids": result.affected_ids }))
}

/// Change the shape of a geometry object with one operation, as one undo step.
/// A refused operation, or one whose result cannot be saved, changes nothing and
/// says why. Corner and face ids come from level_editor_get_geometry.
///
/// # Arguments
/// * `operation` - One operation as {"name":{fields}}. Lengths are in metres,
///   angles in degrees, an edge is [corner,corner]. The names and fields are:
///   move_vertices{vertices,offset}; move_edges{edges,offset};
///   move_faces{faces,offset}; extrude_faces{faces,offset};
///   extrude_edges{edges,offset}; delete_faces{faces}; hollow{thickness};
///   opening{corner,across,up,depth}; set_material{faces,material};
///   set_edges{edges,hard}; transform{vertices,pivot,scale,rotation,offset};
///   push_faces{faces,distance}; split_edge{edge,at}; connect{a,b};
///   cut{from,to} where from is [[corner,corner],at]; insert_loop{edge,at};
///   inset{faces,distance}; bridge{a,b}; merge{vertices};
///   dissolve_edges{edges}; dissolve_vertices{vertices}; fill_hole{edges};
///   clip{point,normal,cap}; mirror{axis,pivot} (axis 0, 1 or 2); flip{faces};
///   bevel{edges,width}; thicken{distance}; soft_move{vertices,offset,radius};
///   split_to_quads{faces}. Examples:
///   {"move_faces":{"faces":[1],"offset":[0,1,0]}}, {"hollow":{"thickness":0.2}},
///   {"opening":{"corner":[-0.5,0,1],"across":[1,0,0],"up":[0,2,0],"depth":1}}.
///   An opening's rectangle is seen from the front: across x up points at the
///   viewer, and depth is how far behind it a wall's far side may be.
/// * `id` - The object's id. Give this or ids.
/// * `ids` - Only for opening: objects that stand against each other, all cut in
///   one step. The opening is then in the world's space, not an object's.
#[tool(category = "level_editor", effect = "writes")]
pub fn level_editor_edit_geometry(
    ctx: &ToolContext,
    operation: Value,
    id: Option<String>,
    ids: Option<Vec<String>>,
) -> Result<Value> {
    let operation: Operation = serde_json::from_value(operation)?;
    // A kept hotspot face is laid again from the sheets: read them before the
    // level is locked.
    hotspots::project_sheets(false);
    let state_arc = edit_scene(ctx)?;
    let mut state = state_arc.write();
    match (id, ids) {
        (Some(id), None) => {
            changeable(&state, &id)?;
            let changed = target::edit(&mut state, &id, &operation).map_err(|refusal| {
                anyhow!(
                    "{refusal} (faces: {:?})",
                    refusal.faces.iter().map(|f| f.0).collect::<Vec<_>>()
                )
            })?;
            let target = target::find(&state, &id).ok_or_else(|| anyhow!("The object is gone"))?;
            let mut value = summary(&target);
            value["changed"] = changed.into();
            Ok(value)
        }
        (None, Some(ids)) => {
            let Operation::Opening(opening) = operation else {
                bail!("Only opening takes several objects; give one id");
            };
            cut_through(&mut state, &ids, &opening)
        }
        _ => bail!("Give one of id and ids"),
    }
}

fn cut_through(state: &mut LevelEditorState, ids: &[String], opening: &Opening) -> Result<Value> {
    let targets = all_changeable(state, ids)?;
    let cut = target::cut(&targets, opening).map_err(|refusal| anyhow!("{refusal}"))?;
    let writes = cut
        .into_iter()
        .map(|(i, shape)| {
            let target = &targets[i];
            let component =
                target::with_shape(&target.component, &shape).map_err(|e| anyhow!(e))?;
            Ok((target.id.clone(), component))
        })
        .collect::<Result<Vec<_>>>()?;
    let shapes = Shapes {
        writes,
        ..Shapes::default()
    };
    written(commands::write_all(
        state,
        &commands::label("opening"),
        shapes,
    ))
}

// ── Dressing faces ─────────────────────────────────────────────────────────

/// A material: a blockout colour's number, or a path in the project.
#[derive(Deserialize)]
#[serde(untagged)]
enum MaterialRef {
    Blockout(u8),
    Path(String),
}

#[derive(Deserialize)]
struct FaceRef {
    id: String,
    face: FaceId,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum AlignmentSource {
    /// Copy this face's alignment and material.
    From {
        from: FaceRef,
    },
    Values(Alignment),
}

fn kept() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Dress {
    Material(MaterialRef),
    ReplaceMaterial {
        from: MaterialRef,
        to: MaterialRef,
    },
    Texture(String),
    Alignment(AlignmentSource),
    Hotspot {
        #[serde(default)]
        seed: u32,
        #[serde(default = "kept")]
        keep: bool,
    },
    Refit {},
}

#[derive(Deserialize)]
struct DressTarget {
    id: String,
    #[serde(default)]
    faces: Vec<FaceId>,
}

/// The extensions of the files a shape's material slot can name: a surface
/// document or an image.
const MATERIAL_FILES: [&str; 7] = ["mat", "png", "jpg", "jpeg", "tga", "bmp", "webp"];

/// The extension of a shader-graph material, which is a folder holding its
/// graph.
const MATERIAL_FOLDER: &str = "material";

/// Whether `path` is something a material slot can name. Reads the disk.
fn is_material(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    if ext.eq_ignore_ascii_case(MATERIAL_FOLDER) {
        engine_fs::virtual_fs::is_file(&path.join(SHADER_GRAPH_FILE))
    } else {
        MATERIAL_FILES.iter().any(|m| ext.eq_ignore_ascii_case(m))
            && engine_fs::virtual_fs::is_file(path)
    }
}

/// The blockout colour or the file of the project `named` stands for, as a slot
/// saves it. Reads the disk: not while the level is locked.
fn material_entry(named: &MaterialRef) -> Result<MaterialEntry> {
    let number = match named {
        MaterialRef::Blockout(number) => Some(usize::from(*number)),
        MaterialRef::Path(text) => match text.strip_prefix(BLOCKOUT_PREFIX) {
            Some(rest) => Some(rest.parse()?),
            None => None,
        },
    };
    if let Some(number) = number {
        if !(1..=9).contains(&number) {
            bail!("The blockout colours are 1 to 9");
        }
        return Ok(MaterialEntry::blockout(number));
    }
    let MaterialRef::Path(text) = named else {
        bail!("A material is a blockout number or a path");
    };
    let project = engine_state::get_project_path()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("No project is open"))?;
    project_material(&project, text)
}

/// The material or image at `text` in `project`.
fn project_material(project: &Path, text: &str) -> Result<MaterialEntry> {
    let found = in_project(project, Path::new(text), Access::Read)?;
    if !is_material(&found.path) {
        bail!("The project has no material '{text}'");
    }
    Ok(MaterialEntry {
        material: found.relative.to_string_lossy().replace('\\', "/"),
        size: [1.0, 1.0],
    })
}

/// A material a shape may already use, by the name its slot holds. It need not
/// be a file any more.
fn slot_name(named: &MaterialRef) -> String {
    match named {
        MaterialRef::Blockout(number) => format!("{BLOCKOUT_PREFIX}{number}"),
        MaterialRef::Path(text) => text.replace('\\', "/"),
    }
}

fn texture_command(name: &str) -> Result<Command> {
    let id = |c: &Command| commands::entry_for(*c).map(|e| e.id);
    dress::TEXTURE
        .into_iter()
        .find(|c| id(c) == Some(name))
        .ok_or_else(|| {
            let known: Vec<_> = dress::TEXTURE.iter().filter_map(id).collect();
            anyhow!(
                "Unknown texture command '{name}'; one of {}",
                known.join(", ")
            )
        })
}

fn usable(a: &Alignment) -> bool {
    let axis = |v: [f32; 3]| v.iter().all(|x| x.is_finite()) && v.iter().any(|x| *x != 0.0);
    axis(a.u_axis)
        && axis(a.v_axis)
        && a.scale.iter().all(|s| s.is_finite() && s.abs() >= 1e-6)
        && a.offset.iter().all(|o| o.is_finite())
}

/// Give faces of geometry objects their materials and textures, as one undo
/// step. An unknown face or material, or a hotspot without a sheet, is refused
/// and nothing changes. level_editor_get_geometry gives face ids and each face's
/// material and alignment.
///
/// # Arguments
/// * `action` - One of:
///   {"material":M} puts M on the faces. M is a blockout colour 1 to 9 or a
///   material or image path in the project, such as "materials/Brick.material".
///   {"replace_material":{"from":M,"to":M}} replaces one material with another on
///   the targets, or over the whole level (locked objects left) with no targets.
///   {"texture":NAME} with NAME one of fit, justify_left, justify_centre,
///   justify_right, align_world, wrap (in the order of the faces), follow_quads
///   (from the first face), rotate_texture (90 degrees), scale_up, scale_down,
///   nudge_left, nudge_right, nudge_up, nudge_down.
///   {"alignment":{"u_axis":[x,y,z],"v_axis":[x,y,z],"scale":[u,v],"offset":[u,v]}}
///   with scale in metres per repeat, or {"alignment":{"from":{"id":..,"face":..}}}
///   to copy that face's alignment and material.
///   {"hotspot":{"seed":0,"keep":true}} lays a rectangle of the material's
///   hotspot sheet on each face; another seed picks another, and keep lays the
///   face again when its size changes.
///   {"refit":{}} lays every face of the level from an older sheet again.
/// * `targets` - [{"id":..,"faces":[..]}]. Not for refit; optional for
///   replace_material, which ignores faces.
#[tool(category = "level_editor", effect = "writes")]
pub fn level_editor_dress_geometry(
    ctx: &ToolContext,
    action: Value,
    targets: Option<Vec<Value>>,
) -> Result<Value> {
    let action: Dress = serde_json::from_value(action).map_err(|e| anyhow!("action: {e}"))?;
    let targets: Vec<DressTarget> = targets
        .unwrap_or_default()
        .into_iter()
        .map(serde_json::from_value)
        .collect::<std::result::Result<_, _>>()
        .map_err(|e| anyhow!("targets: {e}"))?;
    match &action {
        Dress::Refit {} if !targets.is_empty() => bail!("refit takes no targets"),
        Dress::Refit {} | Dress::ReplaceMaterial { .. } => {}
        _ if targets.is_empty() => bail!("Name the targets"),
        _ => {
            if let Some(t) = targets.iter().find(|t| t.faces.is_empty()) {
                bail!("'{}' names no faces", t.id);
            }
        }
    }

    // The disk is read here, before the level is locked.
    let material = match &action {
        Dress::Material(named) => Some(material_entry(named)?),
        Dress::ReplaceMaterial { to, .. } => Some(material_entry(to)?),
        _ => None,
    };
    let sheets = match &action {
        Dress::Hotspot { .. } | Dress::Refit {} => hotspots::project_sheets(true),
        _ => hotspots::project_sheets(false),
    };
    if matches!(action, Dress::Hotspot { .. } | Dress::Refit {}) && sheets.is_empty() {
        bail!("The project has no hotspot sheet");
    }

    let state_arc = edit_scene(ctx)?;
    let mut state = state_arc.write();
    let named: Vec<String> = targets.iter().map(|t| t.id.clone()).collect();
    let found = all_changeable(&state, &named)?;
    for (found, target) in found.iter().zip(&targets) {
        known_faces(found, &target.faces)?;
    }
    let paired = || found.iter().zip(targets.iter().map(|t| t.faces.as_slice()));

    let (label, writes) = match &action {
        Dress::Material(_) => {
            let entry = material.ok_or_else(|| anyhow!("No material"))?;
            let writes = paired()
                .map(|(target, faces)| {
                    let component =
                        dress::with_material(target, faces, &entry).map_err(|e| anyhow!(e))?;
                    Ok((target.id.clone(), component))
                })
                .collect::<Result<Vec<_>>>()?;
            ("material", writes)
        }
        Dress::ReplaceMaterial { from, .. } => {
            let with = material.ok_or_else(|| anyhow!("No material"))?;
            let from = slot_name(from);
            let over: Vec<Target> = if found.is_empty() {
                all_of_level(&state)
            } else {
                found.clone()
            };
            let writes = dress::replaced(&over, &from, &with);
            if writes.is_empty() {
                bail!("No shape named uses the material '{from}'");
            }
            ("replace_material", writes)
        }
        Dress::Texture(name) => {
            let command = texture_command(name)?;
            let mut writes = Vec::new();
            for (target, faces) in paired() {
                if command == Command::Wrap && faces.len() < 2 {
                    bail!("wrap takes two or more faces of '{}'", target.id);
                }
                let (component, refused) =
                    dress::textured(target, faces, command, None, None).map_err(|e| anyhow!(e))?;
                refuse(target, name, &refused)?;
                writes.push((target.id.clone(), component));
            }
            (
                commands::entry_for(command).map_or("material", |e| e.id),
                writes,
            )
        }
        Dress::Alignment(source) => {
            let (alignment, material) = match source {
                AlignmentSource::From { from } => {
                    let source = target::find(&state, &from.id)
                        .ok_or_else(|| anyhow!("No geometry object '{}'", from.id))?;
                    known_faces(&source, std::slice::from_ref(&from.face))?;
                    let face = &source.shape.faces()[&from.face];
                    let material = source.materials().get(face.material as usize).cloned();
                    (face.alignment, material)
                }
                AlignmentSource::Values(values) => {
                    if !usable(values) {
                        bail!(
                            "The alignment needs axes that are not zero and a scale that is not zero"
                        );
                    }
                    (Some(*values), None)
                }
            };
            let mut writes = Vec::new();
            for (target, faces) in paired() {
                let (component, refused) = dress::textured(
                    target,
                    faces,
                    Command::ApplyAlignment,
                    alignment,
                    material.as_ref(),
                )
                .map_err(|e| anyhow!(e))?;
                refuse(target, "alignment", &refused)?;
                writes.push((target.id.clone(), component));
            }
            ("apply_alignment", writes)
        }
        Dress::Hotspot { seed, keep } => {
            let mut writes = Vec::new();
            for (target, faces) in paired() {
                let laid =
                    hotspots::laid(target, faces, &sheets, *seed, *keep).map_err(|e| anyhow!(e))?;
                refuse(target, "hotspot", &laid.skipped)?;
                writes.extend(laid.component.map(|c| (target.id.clone(), c)));
            }
            ("apply_hotspot", writes)
        }
        Dress::Refit {} => {
            let (writes, _) =
                hotspots::refitted(&all_of_level(&state), &sheets).map_err(|e| anyhow!(e))?;
            ("refit", writes)
        }
    };
    let shapes = Shapes {
        writes,
        ..Shapes::default()
    };
    written(commands::write_all(
        &mut state,
        &commands::label(label),
        shapes,
    ))
}

fn refuse(target: &Target, what: &str, faces: &[FaceId]) -> Result<()> {
    if !faces.is_empty() {
        bail!(
            "{what} could not be done on faces {:?} of '{}'; nothing was changed",
            faces.iter().map(|f| f.0).collect::<Vec<_>>(),
            target.id
        );
    }
    Ok(())
}

// ── Whole shapes ───────────────────────────────────────────────────────────

/// The smallest width and height of a sweep, in metres.
const THINNEST_SWEEP: f32 = 0.01;

/// Work on whole geometry objects, as one undo step. Answers the ids of the
/// shapes changed, made and removed. A result over 2,000 faces or 200 KB of
/// saved shape is refused.
///
/// # Arguments
/// * `action` - join (two or more shapes become the first), split (one shape,
///   halved along its longest side), detach (the faces become a new shape),
///   apply_scale (the size each is shown at goes into its corners), or sweep (a
///   new shape of a rectangle swept along a spline object).
/// * `ids` - The geometry objects; for sweep, the one object with the spline.
/// * `faces` - For detach: the face ids.
/// * `width` - For sweep: the width, in metres.
/// * `height` - For sweep: the height, in metres.
#[tool(category = "level_editor", effect = "writes")]
pub fn level_editor_combine_geometry(
    ctx: &ToolContext,
    action: String,
    ids: Vec<String>,
    faces: Option<Vec<u32>>,
    width: Option<f32>,
    height: Option<f32>,
) -> Result<Value> {
    let one = || match ids.as_slice() {
        [id] => Ok(id.as_str()),
        _ => Err(anyhow!("{action} takes one object")),
    };
    hotspots::project_sheets(false);
    let state_arc = edit_scene(ctx)?;
    let mut state = state_arc.write();
    match action.as_str() {
        "join" => {
            let targets = all_changeable(&state, &ids)?;
            if targets.len() < 2 {
                bail!("join takes two or more objects");
            }
            for removed in &ids[1..] {
                if target::has_others_under(&state, removed, &ids) {
                    bail!("'{removed}' has objects under it, which join would remove");
                }
            }
            written(combine::join(&mut state, &targets))
        }
        "split" => {
            let target = changeable(&state, one()?)?;
            written(combine::split(&mut state, &target, false))
        }
        "detach" => {
            let target = changeable(&state, one()?)?;
            let faces: Vec<FaceId> = faces.unwrap_or_default().into_iter().map(FaceId).collect();
            if faces.is_empty() {
                bail!("detach takes faces");
            }
            known_faces(&target, &faces)?;
            written(combine::detach(&mut state, &target, &faces, false))
        }
        "apply_scale" => {
            let targets = all_changeable(&state, &ids)?;
            if targets.is_empty() {
                bail!("Name the objects");
            }
            written(combine::apply_scale(&mut state, &targets))
        }
        "sweep" => {
            let id = one()?;
            let (Some(width), Some(height)) = (width, height) else {
                bail!("sweep takes a width and a height");
            };
            if ![width, height]
                .iter()
                .all(|v| v.is_finite() && *v >= THINNEST_SWEEP)
            {
                bail!("The width and height are at least {THINNEST_SWEEP} m");
            }
            let (component, at) =
                sweep::component_along(&state, id, width, height).map_err(|e| anyhow!(e))?;
            let shapes = Shapes {
                add: vec![NewShape {
                    name: commands::label_name("sweep"),
                    component,
                    transform: scene_edit::Transform {
                        position: at,
                        rotation: [0.0; 3],
                        scale: [1.0; 3],
                    },
                    parent: None,
                }],
                ..Shapes::default()
            };
            written(commands::write_all(
                &mut state,
                &commands::label("sweep"),
                shapes,
            ))
        }
        other => bail!("Unknown action '{other}'; join, split, detach, apply_scale or sweep"),
    }
}

// ── Mesh files ─────────────────────────────────────────────────────────────

/// Write geometry as mesh files under assets/geometry/, and answer their paths.
/// With ids, each shape gets a file of its own named by its id, as "Save as
/// mesh" does. With none, the level's solid geometry is merged into one file for
/// each cell of 128 m, as "Merge into meshes" does. A file of the same name is
/// replaced, which cannot be undone. The level is not changed.
///
/// # Arguments
/// * `ids` - The geometry objects to write, or none for the whole level.
#[tool(category = "level_editor", effect = "destructive")]
pub fn level_editor_bake_geometry(ctx: &ToolContext, ids: Option<Vec<String>>) -> Result<Value> {
    let state_arc = edit_scene(ctx)?;
    // The shapes are copied and the level released before anything is written.
    let jobs = {
        let state = state_arc.read();
        match ids.filter(|ids| !ids.is_empty()) {
            Some(ids) => {
                let targets = ids
                    .iter()
                    .map(|id| {
                        target::find(&state, id).ok_or_else(|| anyhow!("No geometry object '{id}'"))
                    })
                    .collect::<Result<Vec<_>>>()?;
                export::each(targets)
            }
            None => export::cells(target::all(&state)),
        }
    };
    let files = export::write_jobs(&jobs).map_err(|e| anyhow!(e))?;
    Ok(json!({ "files": files }))
}

/// The namespace these tools are registered under.
pub const AI_TOOL_NAMESPACE: &str = module_path!();

#[cfg(test)]
#[path = "ai_tools_tests.rs"]
mod tests;

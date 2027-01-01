//! The assistant's geometry tools: the same shapes and the same operations the
//! tool mode uses. Each call is one undo step.

use anyhow::{Result, anyhow, bail};
use geometry_component::GeometryComponent;
use geometry_kernel::{Operation, Primitive};
use serde_json::{Value, json};
use tool_registry::ToolContext;
use tool_registry_macros::tool;
use ui_level_editor::ai_tools::{edit_scene, open_scene};

use crate::target::{self, Target};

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
            })
        })
        .collect();
    value
}

/// List the level's geometry objects.
#[tool(category = "level_editor", effect = "read_only")]
pub fn level_editor_list_geometry(ctx: &ToolContext) -> Result<Value> {
    let state_arc = open_scene(ctx)?;
    let state = state_arc.read();
    Ok(target::all(&state).iter().map(summary).collect())
}

/// The corners, faces and materials of one geometry object, with the ids that
/// operations take. Positions are in the object's space, in metres.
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

/// Change a geometry object's shape with one operation. A refused operation
/// changes nothing and says why.
///
/// # Arguments
/// * `id` - The object's id.
/// * `operation` - The operation, such as {"MoveFaces":{"faces":[1],"offset":[0,1,0]}},
///   {"Hollow":{"thickness":0.2}} or
///   {"Opening":{"corner":[..],"across":[..],"up":[..],"depth":1}}.
#[tool(category = "level_editor", effect = "writes")]
pub fn level_editor_edit_geometry(
    ctx: &ToolContext,
    id: String,
    operation: Value,
) -> Result<Value> {
    let operation: Operation = serde_json::from_value(operation)?;
    let state_arc = edit_scene(ctx)?;
    let mut state = state_arc.write();
    let Some(found) = target::find(&state, &id) else {
        bail!("No geometry object '{id}'");
    };
    if found.locked {
        bail!("The object is locked");
    }
    target::edit(&mut state, &id, &operation).map_err(|refusal| {
        anyhow!(
            "{refusal} (faces: {:?})",
            refusal.faces.iter().map(|f| f.0).collect::<Vec<_>>()
        )
    })?;
    let target = target::find(&state, &id).ok_or_else(|| anyhow!("The object is gone"))?;
    Ok(summary(&target))
}

/// The namespace these tools are registered under.
pub const AI_TOOL_NAMESPACE: &str = module_path!();

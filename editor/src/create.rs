//! The Create menu's shapes.

use geometry_component::GeometryComponent;
use geometry_kernel::Primitive;
use rust_i18n::t;
use ui_level_editor::LevelEditorState;
use ui_level_editor::commands::CommandResult;

use crate::target;

fn add(state: &mut LevelEditorState, name: &str, primitive: &Primitive) -> CommandResult {
    match GeometryComponent::from_primitive(primitive) {
        Ok(component) => target::create(state, name, component, [0.0; 3], [0.0; 3]),
        Err(_) => CommandResult::noop("The shape could not be made"),
    }
}

pub fn block_label() -> String {
    t!("Geometry.Create.Block").to_string()
}

pub fn stairs_label() -> String {
    t!("Geometry.Create.Stairs").to_string()
}

pub fn block(state: &mut LevelEditorState) -> CommandResult {
    add(
        state,
        &t!("Geometry.Name.block"),
        &Primitive::Block { size: [2.0; 3] },
    )
}

pub fn stairs(state: &mut LevelEditorState) -> CommandResult {
    let primitive = Primitive::Stairs {
        width: 2.0,
        height: 2.0,
        depth: 3.0,
        steps: 10,
    };
    add(state, &t!("Geometry.Name.stairs"), &primitive)
}

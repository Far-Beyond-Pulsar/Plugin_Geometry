//! What the geometry plugin registers for the editor: the Geometry tool mode,
//! its selection follow-up and keys, the gizmo's scale taken into the shape,
//! the Create menu's shapes, the hotspot editor and the assistant's tools.

use geometry_editor::{
    GeometryMode, ai_tools, applies_to, create, follow_selection, handle, hotspots, keys, target,
};
use ui_level_editor::extend::{
    AiToolNamespace, CreateEntry, ModeShortcut, SelectionFollowUp, SelectionModeKey,
    ToolHandleMoved, ToolModeRegistration, TransformBake,
};

pub(crate) fn build(p: &mut pulsar_plugins::PluginBuilder) {
    p.add(ToolModeRegistration {
        origin: p.origin(),
        id: "geometry.model",
        order: 15,
        make: || Box::new(GeometryMode),
    });
    p.add(SelectionFollowUp {
        origin: p.origin(),
        id: "geometry.follow",
        follow: follow_selection,
    });
    // 1, 2 and 3 on a selected shape enter the mode with corners, edges or faces.
    p.add(SelectionModeKey {
        origin: p.origin(),
        id: "geometry.elements",
        keys: &["1", "2", "3"],
        mode: "geometry.model",
        applies: applies_to,
    });
    for shortcut in keys::SHORTCUTS {
        p.add(ModeShortcut {
            origin: p.origin(),
            id: shortcut.id,
            mode: "geometry.model",
            keys: shortcut.keys,
            context: keys::PREDICATE,
            action: shortcut.action,
            run: shortcut.run,
        });
    }
    p.add(ToolHandleMoved {
        origin: p.origin(),
        id: "geometry.elements",
        moved: handle::moved,
    });
    p.add(TransformBake {
        origin: p.origin(),
        id: "geometry.scale",
        bake: target::bake_scale,
    });
    macro_rules! create_entry {
        ($id:literal, $order:literal, $label:path, $create:path) => {
            p.add(CreateEntry {
                origin: p.origin(),
                id: $id,
                menu_label: Some($label),
                environment_label: None,
                quick_add: None,
                offered: None,
                order: $order,
                create: $create,
            });
        };
    }
    create_entry!("geometry.block", 900, create::block_label, create::block);
    create_entry!("geometry.stairs", 901, create::stairs_label, create::stairs);
    p.add(plugin_manager::PluginEditorProvider {
        origin: p.origin(),
        id: hotspots::PROVIDER_ID,
        create: hotspots::HotspotEditorProvider::create,
    });
    p.add(AiToolNamespace {
        origin: p.origin(),
        namespace: ai_tools::AI_TOOL_NAMESPACE,
    });
}

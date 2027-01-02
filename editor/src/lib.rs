//! Geometry (`pulsar.geometry`): the editor crate -- the Geometry tool mode,
//! its panel, the hotspot sheet editor and the assistant's geometry tools. It
//! registers nothing itself: the plugin's root crate submits them through the
//! level editor's extension points.

rust_i18n::i18n!("locales", fallback = "en");

pub mod ai_tools;
pub mod combine;
pub mod commands;
pub mod create;
pub mod drag;
pub mod dress;
pub mod export;
pub mod handle;
pub mod hotspots;
pub mod keys;
pub mod mode;
pub mod overlay;
mod panel;
pub mod pick;
pub mod presets;
pub mod problems;
pub mod shared;
pub mod state;
pub mod sweep;
pub mod target;
pub mod view;

use pulsar_scenedb::{Entity, World};
use ui_level_editor::LevelEditorState;

pub use mode::{GEOMETRY_MODE, GeometryMode};
use state::GeometryStateExt as _;

/// Follows a selection made elsewhere: elements of objects no longer selected
/// are dropped, and the Problems panel hears what is wrong now.
pub fn follow_selection(state: &mut LevelEditorState) {
    let chosen = state.scene.selected_objects();
    let stale = state
        .geometry()
        .selection
        .keys()
        .any(|id| !chosen.contains(id));
    if stale {
        state
            .geometry_mut()
            .selection
            .retain(|id, _| chosen.contains(id));
    }
    problems::publish(state);
}

/// Whether the 1, 2 and 3 keys enter the Geometry mode for this object.
pub fn applies_to(world: &World, entity: Entity) -> bool {
    target::is_geometry(world, entity)
}

/// The text of a key made at run time.
pub(crate) fn text(key: String) -> String {
    rust_i18n::t!(key.as_str()).to_string()
}

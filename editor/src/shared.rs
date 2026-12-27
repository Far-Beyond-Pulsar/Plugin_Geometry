//! A shape in a shared session: its outline in the colour of whoever else has
//! it selected, with their name, and a warning before a second person starts
//! to edit it. Nothing is locked.

use pulsar_scene_model::RemoteSelected;
use pulsar_scene_model::world_ext::SceneWorldExt as _;
use rust_i18n::t;
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;
use crate::target::{self, Target};

fn color(rgb: u32) -> [f32; 4] {
    let part = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
    [part(16), part(8), part(0), 1.0]
}

/// A shape somebody else has selected: the shape, their names and a colour.
pub struct Held {
    pub target: Target,
    pub names: String,
    pub color: [f32; 4],
}

/// Looks only at the objects marked as selected by others, so it costs nothing
/// outside a shared session.
pub fn held(state: &LevelEditorState) -> Vec<Held> {
    let marked: Vec<String> = {
        let world = state.scene.world();
        world
            .query::<&RemoteSelected>()
            .filter_map(|(entity, _)| Some(world.stable_id_of(entity)?.to_string()))
            .collect()
    };
    // One pass over the shapes for all of them.
    target::named(state, &marked)
        .into_iter()
        .filter_map(|target| {
            let others = state.scene.others_selecting(&target.id);
            let first = others.first()?.1;
            Some(Held {
                names: others
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect::<Vec<_>>()
                    .join(", "),
                color: color(first),
                target,
            })
        })
        .collect()
}

/// Whether to hold back an edit of `ids` because someone else has one of them.
/// It says who the first time; the same edit asked again goes ahead.
pub fn hold_back(state: &mut LevelEditorState, ids: &[String]) -> bool {
    let tool = state.geometry();
    for id in ids {
        if tool.warned.contains(id) {
            continue;
        }
        let others = state.scene.others_selecting(id);
        if others.is_empty() {
            continue;
        }
        let names: Vec<String> = others.into_iter().map(|(name, _)| name).collect();
        let tool = state.geometry_mut();
        tool.warned.insert(id.clone());
        tool.message = Some(t!("Geometry.Message.Held", who = names.join(", ")).to_string());
        return true;
    }
    false
}

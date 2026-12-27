//! The project's named door and window sizes, kept in the project so that
//! everyone on it has the same list.

use std::path::PathBuf;
use std::sync::Arc;

use geometry_api::{OPENING_PRESETS_FILE, OpeningPreset, default_openings, parse_openings};
use glam::DVec3;
use rust_i18n::t;
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;

fn path() -> Option<PathBuf> {
    engine_state::get_project_path().map(|root| PathBuf::from(root).join(OPENING_PRESETS_FILE))
}

/// The project's list; the sizes a project starts with when it has none.
fn read() -> Result<Vec<OpeningPreset>, String> {
    let Some(path) = path() else {
        return Ok(default_openings());
    };
    if !engine_fs::virtual_fs::exists(&path).unwrap_or(false) {
        return Ok(default_openings());
    }
    let bytes = engine_fs::virtual_fs::read_file(&path).map_err(|e| e.to_string())?;
    parse_openings(&String::from_utf8_lossy(&bytes))
        .map_err(|e| t!("Geometry.Message.BadPresets", error = e.to_string()).to_string())
}

/// Reads the list again, for when the tool starts.
pub fn refresh(state: &mut LevelEditorState) {
    let (list, error) = match read() {
        Ok(list) => (list, None),
        Err(error) => (default_openings(), Some(error)),
    };
    let tool = state.geometry_mut();
    tool.preset = tool.preset.filter(|&i| i < list.len());
    tool.openings = Arc::new(list);
    if error.is_some() {
        tool.message = error;
    }
}

/// Adds the last opening's size to the project's list, named by its size. A
/// list that cannot be read is left as it is.
pub fn keep_last(state: &mut LevelEditorState) {
    let Some([width, height, sill]) = state.geometry().last_opening else {
        return;
    };
    let result = read().and_then(|mut list| {
        let path = path().ok_or_else(|| t!("Geometry.Message.NoProject").to_string())?;
        list.push(OpeningPreset {
            name: format!("{width:.2} x {height:.2}"),
            width,
            height,
            sill,
        });
        let text = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
        if let Some(folder) = path.parent() {
            engine_fs::virtual_fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        engine_fs::virtual_fs::write_file_atomically(&path, text.as_bytes())
            .map_err(|e| e.to_string())
    });
    match result {
        Ok(()) => refresh(state),
        Err(error) => state.geometry_mut().message = Some(error),
    }
}

/// The corners of `preset` on a wall, centred where the wall was clicked and
/// standing on the wall's bottom edge, raised by the sill.
pub fn corners(preset: &OpeningPreset, at: DVec3, normal: DVec3, bottom: f64) -> [DVec3; 2] {
    let right = DVec3::Y.cross(normal).normalize_or_zero();
    let mut low = at - right * (preset.width as f64 / 2.0);
    low.y = bottom + preset.sill as f64;
    [
        low,
        low + right * preset.width as f64 + DVec3::Y * preset.height as f64,
    ]
}

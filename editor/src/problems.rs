//! What the Problems panel says about the level's geometry: faces that fold or
//! point inwards, shapes close to their limit and hotspot sheets that are gone.

use geometry_api::out_of_date;
use geometry_kernel::Warning;
use pulsar_findings::{Category, Finding, Message, Severity};
use rust_i18n::t;
use ui_level_editor::LevelEditorState;

use crate::target;

const SOURCE: &str = "geometry";
/// From this share of its limits a shape is offered to be split.
pub const SPLIT_AT: f32 = 0.75;

pub fn warning_text(warning: &Warning) -> String {
    match *warning {
        Warning::Bent(face) => t!("Geometry.Warning.Bent", face = face.0).to_string(),
        Warning::InsideOut => t!("Geometry.Warning.InsideOut").to_string(),
    }
}

/// Publishes what is wrong with the level's geometry now; an empty list takes
/// back what was said before.
pub fn publish(state: &LevelEditorState) {
    let mut found = Vec::new();
    // The project is walked for sheets only if a face was laid from one.
    let sheets = std::cell::LazyCell::new(|| crate::hotspots::project_sheets(false));
    for target in target::all(state) {
        if target.shape.faces().values().any(|f| f.fitted.is_some())
            && !out_of_date(&target.shape, &target.materials(), &sheets).is_empty()
        {
            found.push(
                Finding::said(
                    format!("geometry.{}.sheet", target.id),
                    Category::Project,
                    Severity::Warning,
                    Message::new("Geometry.Problem.Sheet", "Faces use an older hotspot sheet"),
                )
                .detail_said(
                    Message::new(
                        "Geometry.Problem.Refit",
                        "%{object}: use Refit in the Geometry tool.",
                    )
                    .with("object", &target.id),
                ),
            );
        }
        for (i, warning) in target.warnings().iter().enumerate() {
            found.push(
                Finding::said(
                    format!("geometry.{}.{i}", target.id),
                    Category::Project,
                    Severity::Warning,
                    Message::new("Geometry.Problem.Shape", "A shape has a problem"),
                )
                .detail_said(
                    Message::new("Geometry.Problem.Detail", "%{object}: %{what}")
                        .with("object", &target.id)
                        .with("what", warning_text(warning)),
                ),
            );
        }
        if target.needs_convex(&state.scene.world()) {
            found.push(
                Finding::said(
                    format!("geometry.{}.convex", target.id),
                    Category::Project,
                    Severity::Warning,
                    Message::new(
                        "Geometry.Problem.Convex",
                        "A moving body needs convex collision",
                    ),
                )
                .detail_said(
                    Message::new(
                        "Geometry.Problem.UseConvex",
                        "%{object}: select it and use Convex collision.",
                    )
                    .with("object", &target.id),
                ),
            );
        }
        if target.fullness() >= SPLIT_AT {
            found.push(
                Finding::said(
                    format!("geometry.{}.full", target.id),
                    Category::Project,
                    Severity::Warning,
                    Message::new("Geometry.Problem.Full", "A shape is nearly full"),
                )
                .detail_said(
                    Message::new(
                        "Geometry.Problem.Split",
                        "%{object}: select it and use Split object.",
                    )
                    .with("object", &target.id),
                ),
            );
        }
    }
    pulsar_findings::publish(SOURCE, found);
}

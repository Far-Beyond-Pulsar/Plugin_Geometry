//! The cut-away view: shapes are not drawn above a height over their floor,
//! and the walls between the camera and the middle of a shape are not drawn at
//! all, so a closed room can be worked on from outside. It changes only the
//! generated parts, which are never saved.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use geometry_component::{build_mesh, set_section, show_mesh, without_faces};
use geometry_kernel::{FaceId, Shape};
use glam::{DVec3, Vec3Swizzles as _};
use pulsar_scene_model::level_instances::InternalPart;
use pulsar_scenedb::{Entity, World};
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;
use crate::target::{self, Target};

/// The walls left out of each component's drawing, by component instance.
pub type Walls = Arc<HashMap<Entity, Arc<BTreeSet<FaceId>>>>;

/// How far the camera moves before the walls are chosen again, in metres.
const STEP: f64 = 0.5;

/// What has been cut.
#[derive(Default)]
pub struct Sections {
    /// The parts cut, by the height each was cut at and the walls left out.
    parts: HashMap<Entity, (u32, Arc<BTreeSet<FaceId>>)>,
    seen: Option<(u64, u32, [i64; 3])>,
    dragged: bool,
}

fn parts(world: &World) -> Vec<(Entity, InternalPart)> {
    world
        .query::<&InternalPart>()
        .map(|(e, p)| (e, *p))
        .collect()
}

/// The walls of `target` that stand between `eye` and the middle of the shape:
/// those facing along the way to the camera and on the camera's side. A camera
/// over the shape hides none.
fn near_walls(target: &Target, shape: &Shape, eye: DVec3) -> BTreeSet<FaceId> {
    let (mut lo, mut hi) = (DVec3::MAX, DVec3::MIN);
    for &p in shape.vertices().values() {
        let p = target.world_point(p);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let centre = (lo + hi) * 0.5;
    if (lo.x..=hi.x).contains(&eye.x) && (lo.z..=hi.z).contains(&eye.z) {
        return BTreeSet::new();
    }
    let towards = (eye - centre).xz().normalize_or_zero();
    shape
        .faces()
        .iter()
        .filter(|(_, face)| {
            let corners: Vec<DVec3> = face
                .outline
                .iter()
                .map(|v| target.world_point(shape.vertices()[v]))
                .collect();
            let normal = (0..corners.len())
                .map(|i| {
                    (corners[i] - corners[0]).cross(corners[(i + 1) % corners.len()] - corners[0])
                })
                .sum::<DVec3>()
                .normalize_or_zero();
            let middle = corners.iter().sum::<DVec3>() / corners.len() as f64;
            let top = corners.iter().map(|c| c.y).fold(f64::MIN, f64::max);
            // The sides of a floor slab are no wall.
            top > lo.y + 0.5
                && normal.y.abs() < 0.5
                && normal.xz().dot(towards).abs() > 0.5
                && (middle - centre).xz().dot(towards) > 0.01
        })
        .map(|(&id, _)| id)
        .collect()
}

fn draw(world: &mut World, part: Entity, target: &Target, hidden: &BTreeSet<FaceId>) {
    let materials = target.materials();
    let mesh = build_mesh(&target.shape, &materials, target.component.smoothing_angle);
    let shown = without_faces(&mesh, &materials, hidden);
    // A shape that would be left with nothing is drawn whole.
    let shown = if shown.indices.is_empty() {
        &mesh
    } else {
        &shown
    };
    show_mesh(world, part, shown, &materials);
}

impl Sections {
    /// Cuts the parts that are not cut as the tool asks. Looks at the shapes
    /// only when the level changed or the camera moved.
    pub fn follow(&mut self, state: &mut LevelEditorState) {
        let height = state
            .geometry()
            .cut_height()
            .filter(|_| !state.play.pie.active);
        let Some(height) = height else {
            if !self.parts.is_empty() {
                clear_sections(state);
                self.parts.clear();
                self.seen = None;
            }
            return;
        };
        // A drag draws its preview whole; ending one, taken or cancelled,
        // leaves a mesh that has to be cut again.
        let tool = state.geometry();
        if tool.drag.is_some() || !tool.handle_preview.is_empty() {
            self.dragged = true;
            return;
        }
        if std::mem::take(&mut self.dragged) {
            self.parts.clear();
            self.seen = None;
        }
        let eye = state.editor.view_eye.map(DVec3::from_array);
        let step = eye.map_or([0; 3], |e| (e / STEP).round().to_array().map(|v| v as i64));
        let seen = (state.scene.world().revision(), height.to_bits(), step);
        if self.seen == Some(seen) {
            return;
        }
        self.seen = Some(seen);
        let targets: HashMap<Entity, Target> = target::all(state)
            .into_iter()
            .map(|t| (t.instance, t))
            .collect();
        let found = parts(&state.scene.world());
        let mut walls = HashMap::new();
        let mut stale = Vec::new();
        for (part, of) in &found {
            let Some(target) = targets.get(&of.instance) else {
                continue;
            };
            let hidden = Arc::new(
                eye.map_or_else(BTreeSet::new, |eye| near_walls(target, &target.shape, eye)),
            );
            if !hidden.is_empty() {
                walls.insert(of.instance, hidden.clone());
            }
            let wanted = (height.to_bits(), hidden);
            let had = self.parts.get(part);
            if had != Some(&wanted) {
                let redraw = had.map_or(!wanted.1.is_empty(), |h| h.1 != wanted.1);
                stale.push((*part, of.instance, redraw, wanted));
            }
        }
        if *state.geometry().walls != walls {
            state.geometry_mut().walls = Arc::new(walls);
        }
        if stale.is_empty() {
            return;
        }
        let mut world = state.scene.world_mut();
        for (part, instance, redraw, wanted) in stale {
            if redraw && let Some(target) = targets.get(&instance) {
                draw(&mut world, part, target, &wanted.1);
            }
            set_section(&mut world, part, Some(height));
            self.parts.insert(part, wanted);
        }
    }
}

/// Draws every shape whole again.
pub fn clear_sections(state: &mut LevelEditorState) {
    let walls = state.geometry().walls;
    let targets = if walls.is_empty() {
        Vec::new()
    } else {
        state.geometry_mut().walls = Default::default();
        target::all(state)
    };
    let mut world = state.scene.world_mut();
    for (part, of) in parts(&world) {
        if walls.contains_key(&of.instance)
            && let Some(target) = targets.iter().find(|t| t.instance == of.instance)
        {
            draw(&mut world, part, target, &BTreeSet::new());
        }
        set_section(&mut world, part, None);
    }
}

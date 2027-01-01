//! Dressing faces: materials and texture alignment, on the faces given. The
//! panel passes its selection and the assistant the ids it was sent.

use geometry_api::{MaterialEntry, format_materials, slot_of};
use geometry_component::GeometryComponent;
use geometry_kernel::{
    Alignment, FaceId, Operation, Shape, align_to_world, apply, fit, follow, justify, nudge,
    rotate_uv, scale_uv, wrap,
};

use crate::commands::Command;
use crate::target::{self, Target};

/// The commands that lay a texture, with the panel's steps.
pub const TEXTURE: [Command; 14] = [
    Command::Fit,
    Command::JustifyLeft,
    Command::JustifyCentre,
    Command::JustifyRight,
    Command::AlignWorld,
    Command::Wrap,
    Command::FollowQuads,
    Command::RotateTexture,
    Command::ScaleTextureUp,
    Command::ScaleTextureDown,
    Command::NudgeLeft,
    Command::NudgeRight,
    Command::NudgeUp,
    Command::NudgeDown,
];

/// How far one nudge moves a texture, in repeats.
const NUDGE: f32 = 0.25;

/// Gives `faces` the material, adding its slot if the shape has none.
pub fn set_face_material(
    component: &mut GeometryComponent,
    shape: &mut Shape,
    faces: &[FaceId],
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

/// The component of `target` with `entry` on `faces`.
pub fn with_material(
    target: &Target,
    faces: &[FaceId],
    entry: &MaterialEntry,
) -> Result<GeometryComponent, String> {
    let mut component = target.component.clone();
    let mut shape = (*target.shape).clone();
    set_face_material(&mut component, &mut shape, faces, entry)?;
    Ok(component)
}

/// The component of `target` after a texture command on `faces`, in their order,
/// and the faces it could not be laid on. `Command::ApplyAlignment` puts
/// `copied` (`None`: metres from the object's origin) and `material` on them.
pub fn textured(
    target: &Target,
    faces: &[FaceId],
    command: Command,
    copied: Option<Alignment>,
    material: Option<&MaterialEntry>,
) -> Result<(GeometryComponent, Vec<FaceId>), String> {
    let mut shape = (*target.shape).clone();
    let mut refused = Vec::new();
    match command {
        Command::Wrap => {
            for pair in faces.windows(2) {
                if !wrap(&mut shape, pair[0], pair[1]) {
                    refused.push(pair[1]);
                }
            }
        }
        Command::FollowQuads => {
            if let Some(&first) = faces.first()
                && follow(&mut shape, first, faces) + 1 < faces.len()
            {
                refused.extend_from_slice(&faces[1..]);
            }
        }
        _ => {
            for &face in faces {
                let done = match command {
                    Command::Fit => fit(&mut shape, face, [1.0, 1.0]),
                    Command::JustifyLeft => justify(&mut shape, face, Some(0.0), None),
                    Command::JustifyCentre => justify(&mut shape, face, Some(0.5), Some(0.5)),
                    Command::JustifyRight => justify(&mut shape, face, Some(1.0), None),
                    Command::AlignWorld => align_to_world(&mut shape, face),
                    Command::RotateTexture => rotate_uv(&mut shape, face, 90.0),
                    Command::ScaleTextureUp => scale_uv(&mut shape, face, [2.0, 2.0]),
                    Command::ScaleTextureDown => scale_uv(&mut shape, face, [0.5, 0.5]),
                    Command::NudgeLeft => nudge(&mut shape, face, [-NUDGE, 0.0]),
                    Command::NudgeRight => nudge(&mut shape, face, [NUDGE, 0.0]),
                    Command::NudgeUp => nudge(&mut shape, face, [0.0, -NUDGE]),
                    Command::NudgeDown => nudge(&mut shape, face, [0.0, NUDGE]),
                    Command::ApplyAlignment => shape.set_alignment(face, copied),
                    _ => false,
                };
                if !done {
                    refused.push(face);
                }
            }
        }
    }
    let mut next = target::with_shape(&target.component, &shape)?;
    // Only the textures changed, so the primitive's numbers still hold.
    next.shape.clone_from(&target.component.shape);
    if command == Command::ApplyAlignment
        && let Some(entry) = material
    {
        set_face_material(&mut next, &mut shape, faces, entry)?;
    }
    Ok((next, refused))
}

/// The shapes of `targets` that use the material `from`, with `with` in its
/// place.
pub fn replaced(
    targets: &[Target],
    from: &str,
    with: &MaterialEntry,
) -> Vec<(String, GeometryComponent)> {
    targets
        .iter()
        .filter_map(|target| {
            let mut list = target.materials();
            let mut found = false;
            for entry in &mut list {
                if entry.material == from {
                    *entry = with.clone();
                    found = true;
                }
            }
            found.then(|| {
                let mut component = target.component.clone();
                component.materials = format_materials(&list);
                (target.id.clone(), component)
            })
        })
        .collect()
}

//! Geometry as mesh files: "Save as mesh" writes the selected shapes, and
//! "Merge into meshes" writes one mesh for the level's solid geometry in each
//! streaming cell. The written files are ordinary project assets; the shapes
//! stay in the level.

use std::collections::BTreeMap;
use std::path::PathBuf;

use geometry_component::{GeometryCollision, build_mesh};
use glam::{DVec3, Vec3};
use helio_mesh_api::MeshUpload;
use meshes_component::mesh_cache::{
    MeshAssetSettings, MeshAssetUpload, MeshLocalBounds, MeshMaterialSlot, MeshSection,
    content_id_for_bytes, encode_asset,
};
use rust_i18n::t;
use ui_level_editor::LevelEditorState;

use crate::state::GeometryStateExt as _;
use crate::target::{self, Target};

/// The folder of the project the meshes go to.
const FOLDER: &str = "assets/geometry";
/// The side of a merge cell, in metres.
const CELL: f64 = 128.0;

struct Chart {
    corners: Vec<(u32, [f32; 2])>,
    size: [f32; 2],
}

/// One flat chart for each face of the mesh that starts at `base`. A face's
/// vertices are its own, so a chart moves no other face's.
fn charts_of(
    vertices: &[helio_mesh_api::PackedVertex],
    base: u32,
    indices: &[u32],
    triangle_faces: &[geometry_kernel::FaceId],
) -> Vec<Chart> {
    let mut faces: BTreeMap<geometry_kernel::FaceId, Vec<u32>> = BTreeMap::new();
    for (triangle, &face) in indices.chunks_exact(3).zip(triangle_faces) {
        faces
            .entry(face)
            .or_default()
            .extend(triangle.iter().map(|i| i + base));
    }
    faces
        .into_values()
        .map(|list| {
            let at = |i: u32| Vec3::from_array(vertices[i as usize].position);
            // The sum over the triangles: a face with holes or a slight bend
            // still has one plane.
            let normal = list
                .chunks_exact(3)
                .map(|t| (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0])))
                .sum::<Vec3>()
                .normalize_or(Vec3::Y);
            let across = normal.any_orthonormal_vector();
            let up = normal.cross(across);
            let mut corners: Vec<(u32, [f32; 2])> = list
                .iter()
                .map(|&i| (i, [at(i).dot(across), at(i).dot(up)]))
                .collect();
            corners.sort_by_key(|c| c.0);
            corners.dedup_by_key(|c| c.0);
            let low = [0, 1].map(|k| corners.iter().map(|c| c.1[k]).fold(f32::MAX, f32::min));
            let mut size = [0.0f32; 2];
            for corner in &mut corners {
                for k in 0..2 {
                    corner.1[k] -= low[k];
                    size[k] = size[k].max(corner.1[k]);
                }
            }
            Chart { corners, size }
        })
        .collect()
}

/// Writes the second coordinates, the ones a lightmap is baked into: every
/// face in a place of its own.
fn unwrap(vertices: &mut [helio_mesh_api::PackedVertex], charts: &[Chart]) {
    let sizes: Vec<[f32; 2]> = charts.iter().map(|c| c.size).collect();
    let packing = geometry_kernel::pack(&sizes);
    for (chart, origin) in charts.iter().zip(&packing.origins) {
        for &(i, at) in &chart.corners {
            vertices[i as usize].set_lightmap_uv([
                (origin[0] + at[0]) * packing.scale,
                (origin[1] + at[1]) * packing.scale,
            ]);
        }
    }
}

/// One mesh of `targets`, its vertices relative to `origin`.
fn merged(targets: &[&Target], origin: DVec3) -> MeshAssetUpload {
    let mut vertices = Vec::new();
    let mut by_material: BTreeMap<String, Vec<u32>> = BTreeMap::new();
    // Each face's vertices and where they lie in its own plane, in metres.
    let mut charts: Vec<Chart> = Vec::new();
    for target in targets {
        let materials = target.materials();
        let mesh = build_mesh(&target.shape, &materials, target.component.smoothing_angle);
        let base = vertices.len() as u32;
        let normal_matrix = target.matrix.inverse().transpose();
        for i in 0..mesh.positions.len() {
            let p = target.world_point(mesh.positions[i]) - origin;
            let turn = |v: [f32; 3]| {
                let v = Vec3::from_array(v).as_dvec3();
                normal_matrix
                    .transform_vector3(v)
                    .normalize_or_zero()
                    .as_vec3()
                    .to_array()
            };
            let t = mesh.tangents[i];
            vertices.push(helio_mesh_api::PackedVertex::from_components(
                p.as_vec3().to_array(),
                turn(mesh.normals[i]),
                mesh.uvs[i],
                turn([t[0], t[1], t[2]]),
                t[3],
            ));
        }
        charts.extend(charts_of(
            &vertices,
            base,
            &mesh.indices,
            &mesh.triangle_faces,
        ));
        for &(slot, first, count) in &mesh.sections {
            let material = materials
                .get(slot as usize)
                .map_or_else(String::new, |m| m.material.clone());
            by_material.entry(material).or_default().extend(
                mesh.indices[first as usize..(first + count) as usize]
                    .iter()
                    .map(|i| i + base),
            );
        }
    }
    unwrap(&mut vertices, &charts);
    let mut indices = Vec::new();
    let mut sections = Vec::new();
    let mut slots = Vec::new();
    for (material, list) in by_material {
        sections.push(MeshSection {
            first_index: indices.len() as u32,
            index_count: list.len() as u32,
            material_slot: slots.len() as u32,
        });
        indices.extend(list);
        slots.push(MeshMaterialSlot {
            name: format!("Slot {}", slots.len() + 1),
            material_asset: material,
            ..Default::default()
        });
    }
    MeshAssetUpload {
        bounds: MeshLocalBounds::from_vertices(&vertices).unwrap_or(MeshLocalBounds::EMPTY),
        geometry: MeshUpload { vertices, indices },
        sections,
        material_slots: slots,
        settings: MeshAssetSettings::default(),
    }
}

/// One mesh file to write: its name and the shapes in it, about `origin`.
pub struct Job {
    name: String,
    targets: Vec<Target>,
    origin: DVec3,
}

/// A file for each shape, named by its object.
pub fn each(targets: Vec<Target>) -> Vec<Job> {
    targets
        .into_iter()
        .map(|target| Job {
            name: target.id.clone(),
            origin: target.matrix.w_axis.truncate(),
            targets: vec![target],
        })
        .collect()
}

/// A file for the solid geometry in each streaming cell.
pub fn cells(targets: Vec<Target>) -> Vec<Job> {
    let mut cells: BTreeMap<[i64; 3], Vec<Target>> = BTreeMap::new();
    for target in targets
        .into_iter()
        .filter(|t| t.component.collision == GeometryCollision::Solid)
    {
        let p = target.matrix.w_axis.truncate();
        let cell = [p.x, p.y, p.z].map(|v| (v / CELL).floor() as i64);
        cells.entry(cell).or_default().push(target);
    }
    cells
        .into_iter()
        .map(|(cell, targets)| Job {
            name: format!("merged_{}_{}_{}", cell[0], cell[1], cell[2]),
            origin: DVec3::new(cell[0] as f64, cell[1] as f64, cell[2] as f64) * CELL,
            targets,
        })
        .collect()
}

/// Writes the files, replacing those of the same name, and gives their paths in
/// the project. Needs no lock on the level.
pub fn write_jobs(jobs: &[Job]) -> Result<Vec<String>, String> {
    if jobs.is_empty() {
        return Ok(Vec::new());
    }
    let root = engine_state::get_project_path()
        .map(PathBuf::from)
        .ok_or_else(|| t!("Geometry.Message.NoProject").to_string())?;
    let folder = root.join(FOLDER);
    engine_fs::virtual_fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    jobs.iter()
        .map(|job| {
            let targets: Vec<&Target> = job.targets.iter().collect();
            let asset = merged(&targets, job.origin);
            let file = format!("{}.mesh", job.name);
            let bytes = encode_asset(&asset, content_id_for_bytes(&asset.geometry));
            engine_fs::virtual_fs::save_file(&folder.join(&file), &bytes)
                .map_err(|e| e.to_string())?;
            Ok(format!("{FOLDER}/{file}"))
        })
        .collect()
}

fn finish(state: &mut LevelEditorState, result: Result<Vec<String>, String>) {
    state.geometry_mut().message = Some(match result {
        Ok(files) => t!(
            "Geometry.Message.MeshesWritten",
            count = files.len(),
            folder = FOLDER
        )
        .to_string(),
        Err(error) => error,
    });
}

/// Writes each selected shape as a mesh file of its own.
pub fn save_selected(state: &mut LevelEditorState) {
    let result = write_jobs(&each(target::selected(state)));
    finish(state, result);
}

/// Writes the level's solid geometry as one mesh per cell.
pub fn bake(state: &mut LevelEditorState) {
    let result = write_jobs(&cells(target::all(state)));
    finish(state, result);
}

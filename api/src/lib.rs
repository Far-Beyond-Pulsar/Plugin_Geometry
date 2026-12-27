//! What the Geometry component's saved values mean, for the component, the
//! editor tools and anything else that reads them: material slots, the
//! blockout palette and the hotspot sheet file (`.hotspot`).

pub use geometry_kernel as kernel;
use geometry_kernel::{Atlas, FaceId, Fitted, Shape};
use serde::{Deserialize, Serialize};

/// What a slot's material string starts with when it names a blockout colour
/// (`blockout:1` to `blockout:9`) rather than a material or image file.
pub const BLOCKOUT_PREFIX: &str = "blockout:";

/// The nine blockout colours (linear RGB), in the order of their keys.
pub const BLOCKOUT: [[f32; 3]; 9] = [
    [0.50, 0.50, 0.50],
    [0.60, 0.20, 0.15],
    [0.65, 0.40, 0.10],
    [0.60, 0.55, 0.12],
    [0.20, 0.45, 0.18],
    [0.10, 0.45, 0.45],
    [0.15, 0.30, 0.65],
    [0.40, 0.20, 0.55],
    [0.80, 0.80, 0.78],
];

/// One material slot of a shape: what the faces with its index are made of,
/// and how large one repeat of the material is, in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialEntry {
    /// A material or image path, or `blockout:N`; empty: the engine default.
    #[serde(default)]
    pub material: String,
    #[serde(default = "one_by_one")]
    pub size: [f32; 2],
}

fn one_by_one() -> [f32; 2] {
    [1.0, 1.0]
}

impl MaterialEntry {
    pub fn blockout(number: usize) -> Self {
        Self {
            material: format!("{BLOCKOUT_PREFIX}{}", number.clamp(1, 9)),
            size: one_by_one(),
        }
    }

    /// The colour of a blockout slot.
    pub fn blockout_color(&self) -> Option<[f32; 3]> {
        let n: usize = self.material.strip_prefix(BLOCKOUT_PREFIX)?.parse().ok()?;
        BLOCKOUT.get(n.checked_sub(1)?).copied()
    }
}

/// The slots saved as text; anything unreadable is one default slot.
pub fn parse_materials(text: &str) -> Vec<MaterialEntry> {
    serde_json::from_str::<Vec<MaterialEntry>>(text)
        .ok()
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| vec![MaterialEntry::blockout(1)])
}

pub fn format_materials(list: &[MaterialEntry]) -> String {
    serde_json::to_string(list).unwrap_or_default()
}

/// The slot of `material`, added when the shape has none; the index a face
/// takes.
pub fn slot_of(list: &mut Vec<MaterialEntry>, entry: &MaterialEntry) -> u16 {
    if let Some(i) = list.iter().position(|m| m.material == entry.material) {
        return i as u16;
    }
    list.push(entry.clone());
    (list.len() - 1) as u16
}

/// The extension of a hotspot sheet file.
pub const HOTSPOT_EXTENSION: &str = "hotspot";
const HOTSPOT_VERSION: u32 = 1;

/// A hotspot sheet: the material it is for and its rectangles.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HotspotSheet {
    #[serde(default)]
    pub version: u32,
    /// The material or image the rectangles are drawn on.
    #[serde(default)]
    pub material: String,
    /// The sheet's size in pixels, for showing and for insets.
    #[serde(default)]
    pub pixels: [u32; 2],
    #[serde(flatten)]
    pub atlas: Atlas,
}

#[derive(Debug, thiserror::Error)]
pub enum SheetError {
    #[error("This hotspot sheet cannot be read: {0}")]
    Damaged(#[from] serde_json::Error),
    #[error("The hotspot sheet was saved by a newer version ({0}).")]
    Newer(u32),
}

impl HotspotSheet {
    pub fn load(text: &str) -> Result<Self, SheetError> {
        let sheet: Self = serde_json::from_str(text)?;
        if sheet.version > HOTSPOT_VERSION {
            return Err(SheetError::Newer(sheet.version));
        }
        Ok(sheet)
    }

    pub fn save(&self) -> String {
        let mut sheet = self.clone();
        sheet.version = HOTSPOT_VERSION;
        serde_json::to_string_pretty(&sheet).unwrap_or_default()
    }
}

/// The sheet drawn on `material`, else the project's only one.
pub fn sheet_for<'a>(sheets: &'a [HotspotSheet], material: &str) -> Option<&'a HotspotSheet> {
    sheets
        .iter()
        .find(|s| s.material == material)
        .or_else(|| sheets.first().filter(|_| sheets.len() == 1))
}

fn material_of<'a>(shape: &Shape, face: FaceId, materials: &'a [MaterialEntry]) -> &'a str {
    shape
        .faces()
        .get(&face)
        .and_then(|f| materials.get(f.material as usize))
        .map_or("", |m| m.material.as_str())
}

/// The faces laid from a sheet that has changed since, or is gone.
pub fn out_of_date(
    shape: &Shape,
    materials: &[MaterialEntry],
    sheets: &[HotspotSheet],
) -> Vec<FaceId> {
    // Once for each sheet, not for each face.
    let stamps: Vec<u64> = sheets.iter().map(|s| s.atlas.stamp()).collect();
    let current = |sheet: &HotspotSheet| {
        sheets
            .iter()
            .position(|s| std::ptr::eq(s, sheet))
            .map(|i| stamps[i])
    };
    shape
        .faces()
        .iter()
        .filter(|(id, face)| {
            face.fitted.is_some_and(|fitted| {
                sheet_for(sheets, material_of(shape, **id, materials)).and_then(current)
                    != Some(fitted.sheet)
            })
        })
        .map(|(&id, _)| id)
        .collect()
}

/// Lays each of `faces` again from its sheet as it is now, with the seed and
/// the Keep fitted choice it had. A face whose sheet is gone is left. Returns
/// how many were laid.
pub fn refit(
    shape: &mut Shape,
    faces: &[FaceId],
    materials: &[MaterialEntry],
    sheets: &[HotspotSheet],
) -> usize {
    let mut count = 0;
    for &face in faces {
        let Some(fitted) = shape.faces().get(&face).and_then(|f| f.fitted) else {
            continue;
        };
        let Some(sheet) = sheet_for(sheets, material_of(shape, face, materials)) else {
            continue;
        };
        if sheet.atlas.apply(shape, face, fitted.seed).is_some() {
            shape.set_fitted(
                face,
                Some(Fitted {
                    sheet: sheet.atlas.stamp(),
                    ..fitted
                }),
            );
            count += 1;
        }
    }
    count
}

/// A door or window size the project holds by name, in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpeningPreset {
    pub name: String,
    pub width: f32,
    pub height: f32,
    /// How far above the bottom of the wall it starts; a door has none.
    #[serde(default)]
    pub sill: f32,
}

/// Where the project keeps its list, under the project's folder.
pub const OPENING_PRESETS_FILE: &str = "assets/geometry/openings.json";

/// The list a project starts with.
pub fn default_openings() -> Vec<OpeningPreset> {
    [
        ("Door", 1.0, 2.1, 0.0),
        ("Double door", 1.8, 2.1, 0.0),
        ("Window", 1.2, 1.2, 0.9),
    ]
    .map(|(name, width, height, sill)| OpeningPreset {
        name: name.to_string(),
        width,
        height,
        sill,
    })
    .to_vec()
}

/// The list saved as `text`, without sizes that could not be cut.
pub fn parse_openings(text: &str) -> Result<Vec<OpeningPreset>, serde_json::Error> {
    let mut list: Vec<OpeningPreset> = serde_json::from_str(text)?;
    list.retain(|p| p.width >= 0.05 && p.height >= 0.05 && p.sill >= 0.0);
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn materials_and_sheets_round_trip() {
        let mut list = parse_materials("");
        assert_eq!(list[0].blockout_color(), Some(BLOCKOUT[0]));
        assert_eq!(slot_of(&mut list, &MaterialEntry::blockout(3)), 1);
        assert_eq!(slot_of(&mut list, &MaterialEntry::blockout(1)), 0);
        assert_eq!(parse_materials(&format_materials(&list)), list);
        let sheet = HotspotSheet {
            material: "textures/trim.png".into(),
            pixels: [1024, 1024],
            ..Default::default()
        };
        let loaded = HotspotSheet::load(&sheet.save()).unwrap();
        assert_eq!(loaded.material, sheet.material);
        assert!(HotspotSheet::load(r#"{"version": 9, "spots": []}"#).is_err());
    }

    #[test]
    fn a_changed_sheet_is_seen_and_laid_again() {
        let mut shape = kernel::Primitive::Block {
            size: [2.0, 2.0, 2.0],
        }
        .build()
        .unwrap();
        let face = *shape.faces().keys().next().unwrap();
        let materials = [MaterialEntry::blockout(1)];
        let mut sheet = HotspotSheet {
            material: materials[0].material.clone(),
            atlas: Atlas {
                spots: vec![kernel::Hotspot {
                    name: "All".into(),
                    min: [0.0, 0.0],
                    size: [1.0, 1.0],
                    real: [1.0, 1.0],
                    rotate: false,
                    mirror: false,
                    repeat: kernel::Repeat::None,
                    inset: 0.0,
                    weight: 1.0,
                }],
            },
            ..Default::default()
        };
        sheet.atlas.apply(&mut shape, face, 0).unwrap();
        let one = std::slice::from_ref(&sheet);
        assert!(out_of_date(&shape, &materials, one).is_empty());
        sheet.atlas.spots[0].inset = 0.01;
        let changed = std::slice::from_ref(&sheet);
        assert_eq!(out_of_date(&shape, &materials, changed), [face]);
        assert_eq!(refit(&mut shape, &[face], &materials, changed), 1);
        assert!(out_of_date(&shape, &materials, changed).is_empty());
        // A change by hand ends it.
        kernel::align_to_world(&mut shape, face);
        assert!(shape.faces()[&face].fitted.is_none());
    }

    #[test]
    fn opening_lists_drop_impossible_sizes() {
        let list = parse_openings(
            r#"[{"name":"Hatch","width":0.6,"height":0.6},{"name":"None","width":0,"height":1}]"#,
        )
        .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].sill, 0.0);
    }
}

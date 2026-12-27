//! The saved form: one text value, `geometry:<version>:<base64 of zlib JSON>`.
//! One value cannot be merged half from one person's edit and half from
//! another's, so a shared session always holds a shape somebody made.

use base64::{Engine as _, engine::general_purpose::STANDARD};

use crate::{Reason, Refusal, Shape};

/// The largest saved value. A shared session refuses one over 256 KB.
pub const MAX_SAVED_BYTES: usize = 200 * 1024;
/// Bounds what a damaged or hostile value may unpack to.
const MAX_UNPACKED_BYTES: usize = 8 * 1024 * 1024;
const PREFIX: &str = "geometry:";
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SaveError {
    #[error("The shape cannot be saved: {0}")]
    Invalid(#[from] Refusal),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error("This is not a saved shape.")]
    NotAShape,
    #[error("The shape was saved by a newer version ({0}).")]
    Newer(u32),
    #[error("The saved shape is damaged.")]
    Damaged,
    #[error("The saved shape is broken: {0}")]
    Invalid(#[from] Refusal),
}

impl Shape {
    fn pack(&self) -> String {
        // Maps are ordered, so equal shapes give equal bytes.
        let json = serde_json::to_vec(self).expect("a shape is plain data");
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&json, 6);
        format!("{PREFIX}{VERSION}:{}", STANDARD.encode(packed))
    }

    /// How large the saved value is, for showing how full the shape is.
    pub fn saved_len(&self) -> usize {
        self.pack().len()
    }

    pub(crate) fn check_size(&self) -> Result<(), Refusal> {
        // Far below the limit even uncompressed: skip packing.
        if self.faces.len() <= 200 && self.vertices.len() <= 500 {
            return Ok(());
        }
        if self.saved_len() > MAX_SAVED_BYTES {
            return Err(Reason::TooLarge.into());
        }
        Ok(())
    }

    pub fn save(&self) -> Result<String, SaveError> {
        self.validate()?;
        let text = self.pack();
        if text.len() > MAX_SAVED_BYTES {
            return Err(Refusal::from(Reason::TooLarge).into());
        }
        Ok(text)
    }

    pub fn load(text: &str) -> Result<Shape, LoadError> {
        let (version, body) = text
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once(':'))
            .ok_or(LoadError::NotAShape)?;
        let version: u32 = version.parse().map_err(|_| LoadError::NotAShape)?;
        if version > VERSION {
            return Err(LoadError::Newer(version));
        }
        if version != VERSION {
            return Err(LoadError::NotAShape);
        }
        if body.len() > MAX_SAVED_BYTES {
            return Err(LoadError::Damaged);
        }
        let packed = STANDARD.decode(body).map_err(|_| LoadError::Damaged)?;
        let json =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, MAX_UNPACKED_BYTES)
                .map_err(|_| LoadError::Damaged)?;
        let shape: Shape = serde_json::from_slice(&json).map_err(|_| LoadError::Damaged)?;
        shape.validate()?;
        Ok(shape)
    }
}

use crate::FaceId;

/// Why an edit was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Reason {
    #[error("The edit names something the shape does not have.")]
    Missing,
    #[error("A number in the edit is not a usable size.")]
    BadNumber,
    #[error("A face would have fewer than three corners or no area.")]
    FlatFace,
    #[error("A face's outline would cross or touch itself or one of its openings. Move it less.")]
    SelfTouching,
    #[error("An opening would leave its face. Move it less, or make the face larger.")]
    HoleOutside,
    #[error("An edge would join more than two faces, or two faces that point opposite ways.")]
    BadEdge,
    #[error("Only an open edge, with one face, can be extruded.")]
    EdgeNotOpen,
    #[error("Hollow needs a plain box.")]
    NotABox,
    #[error("The walls would be thicker than the box. Use a thinner wall.")]
    WallTooThick,
    #[error("There is no parallel face behind this one within the opening depth.")]
    NothingBehind,
    #[error("The rectangle crosses the edge of a wall.")]
    CrossesEdge,
    #[error("The rectangle touches another opening. Move it, or make it smaller.")]
    TouchesOpening,
    #[error(
        "The rectangle touches the edge of the wall on more than one side. Only one side, such as a door's floor, may."
    )]
    TooManyEdges,
    #[error("Something is inside the wall where the opening would go.")]
    Obstructed,
    #[error("The opening would leave a part of no thickness. Move it off the edge.")]
    NoThickness,
    #[error("The shape would have too many faces. Split the object.")]
    TooManyFaces,
    #[error("The shape would be too large to save. Split the object.")]
    TooLarge,
    #[error("Only faces in one plane can be joined.")]
    NotFlat,
    #[error("The two corners are not on one face, or are already joined.")]
    NotOnOneFace,
    #[error("There is no ring of four-cornered faces through this edge.")]
    NoRing,
    #[error("The inset is wider than the face.")]
    InsetTooFar,
    #[error("Bridge needs two separate faces with the same number of corners.")]
    CornersDiffer,
    #[error("There is no open rim here to fill.")]
    NoHole,
    #[error("The plane does not cross the shape.")]
    PlaneMisses,
    #[error("Nothing would be left of the shape.")]
    NothingLeft,
    #[error("Bevel works on a shape with no inward corners.")]
    BevelNeedsConvex,
}

/// A refused edit. The shape it was applied to is unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{reason}")]
pub struct Refusal {
    pub reason: Reason,
    /// The faces at fault, to be highlighted.
    pub faces: Vec<FaceId>,
}

impl From<Reason> for Refusal {
    fn from(reason: Reason) -> Self {
        Refusal {
            reason,
            faces: Vec::new(),
        }
    }
}

impl Reason {
    pub(crate) fn at(self, face: FaceId) -> Refusal {
        Refusal {
            reason: self,
            faces: vec![face],
        }
    }
}

//! Transport data shared by the avatar editor and runtime exporters.
//! Straight-alpha textures, original picture coordinates, layers back to front.

/// A complete puppet. Pixel coordinates start at the top left and y increases down.
pub struct Puppet {
    /// Artist-facing display name.
    pub name: String,
    /// Original picture dimensions in pixels.
    pub size: [u32; 2],
    /// Control parameters in stable order.
    pub parameters: Vec<Parameter>,
    /// Draw in order, starting at the back.
    pub parts: Vec<Part>,
}

/// A scalar control. Authored values lie on an ascending axis including the neutral value.
pub struct Parameter {
    /// Stable Sue name, such as head_yaw or blink_l.
    pub id: String,
    /// Suggested display name in English.
    pub name: String,
    /// Values along the axis, ordered from the minimum to the maximum.
    pub axis: Vec<f32>,
    /// Initial control value.
    pub default: f32,
}

/// A source texture and its deformable mesh.
pub struct Part {
    /// Layer name.
    pub name: String,
    /// Index of the earlier, unclipped part masking this one.
    pub clip_to: Option<usize>,
    /// Base opacity in the range zero to one. Bindings multiply this value.
    pub opacity: f32,
    /// Unassociated RGBA PNG of the cropped layer.
    pub png: Vec<u8>,
    /// Undeformed positions in picture pixels.
    pub vertices: Vec<[f32; 2]>,
    /// Normalized texture coordinates, with zero at the top left.
    pub uvs: Vec<[f32; 2]>,
    /// Triangles ordered top left, top right, bottom right then top left, bottom right, bottom left.
    pub triangles: Vec<[u16; 3]>,
    /// At most one binding per parameter.
    pub bindings: Vec<Binding>,
}

/// How one part responds to one scalar control.
pub struct Binding {
    /// Index in Puppet.parameters.
    pub parameter: usize,
    /// One entry for each stop in the parameter's axis.
    pub forms: Vec<Form>,
}

/// Editable shape at one parameter value.
pub struct Form {
    /// Additive picture-space vertex offsets, one per vertex. Empty means no movement.
    pub deltas: Vec<[f32; 2]>,
    /// Multiply the part's alpha by this factor between zero and one.
    pub opacity: f32,
}

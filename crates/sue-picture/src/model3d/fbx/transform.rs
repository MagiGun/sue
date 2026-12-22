//! FBX uses column vectors and two pivot stacks. A model's geometric
//! offset belongs to its own geometry only. Keep parent rotation separate
//! from stretching to handle the three scaling inheritance modes.

use super::read::Node;

pub(super) type V = [f64; 3];
type Matrix = [V; 3];

const IDENTITY: Matrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
const ZERO: V = [0.; 3];
const ONE: V = [1.; 3];

pub(super) fn bad() -> String {
    tr!("model-fbx-transform")
}

fn add(a: V, b: V) -> V {
    [0, 1, 2].map(|i| a[i] + b[i])
}

pub(super) fn sub(a: V, b: V) -> V {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn unit(v: V) -> Option<[f32; 3]> {
    let length = dot(v, v).sqrt();
    (length.is_finite() && length > 0.).then(|| v.map(|n| (n / length) as f32))
}

fn direction(m: Matrix, v: V) -> V {
    m.map(|row| dot(row, v))
}

fn transpose(m: Matrix) -> Matrix {
    [0, 1, 2].map(|i| m.map(|row| row[i]))
}

fn mul(m: Matrix, n: Matrix) -> Matrix {
    let columns = transpose(n);
    m.map(|row| columns.map(|col| dot(row, col)))
}

fn scaled(m: Matrix, by: V) -> Matrix {
    m.map(|row| [0, 1, 2].map(|i| row[i] * by[i]))
}

fn rotation(angles: V, order: usize) -> Result<Matrix, String> {
    let axes = match order {
        0 => [0, 1, 2],
        1 => [0, 2, 1],
        2 => [1, 2, 0],
        3 => [1, 0, 2],
        4 => [2, 0, 1],
        5 => [2, 1, 0],
        _ => return Err(bad()),
    };
    let mut result = IDENTITY;
    for axis in axes {
        let (sin, cos) = angles[axis].rem_euclid(360.).to_radians().sin_cos();
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        let mut turn = IDENTITY;
        turn[a][a] = cos;
        turn[a][b] = -sin;
        turn[b][a] = sin;
        turn[b][b] = cos;
        result = mul(turn, result);
    }
    Ok(result)
}

fn code(node: &Node<'_>, name: &str, default: usize) -> Result<usize, String> {
    let n = node.scalar(name, default as f64)?;
    if n as usize as f64 != n {
        return Err(bad());
    }
    Ok(n as usize)
}

fn checked(scale: V) -> Result<V, String> {
    if scale.iter().any(|x| !(1.0e-12..=1.0e12).contains(&x.abs())) {
        return Err(bad());
    }
    Ok(scale)
}

#[derive(Clone, Copy)]
pub(super) struct Affine {
    basis: Matrix,
    offset: V,
}

impl Affine {
    pub const IDENTITY: Self = Self {
        basis: IDENTITY,
        offset: ZERO,
    };

    pub fn axes(root: &Node<'_>) -> Result<Self, String> {
        let Some(settings) = root.child("GlobalSettings") else {
            return Ok(Self {
                basis: scaled(IDENTITY, [0.01; 3]),
                offset: ZERO,
            });
        };
        let unit = settings.scalar("UnitScaleFactor", 1.)? * 0.01;
        if !(1.0e-9..=1.0e9).contains(&unit) {
            return Err(bad());
        }
        let mut basis = [ZERO; 3];
        let mut used = [false; 3];
        for (i, (axis, sign)) in [
            ("CoordAxis", "CoordAxisSign"),
            ("UpAxis", "UpAxisSign"),
            ("FrontAxis", "FrontAxisSign"),
        ]
        .into_iter()
        .enumerate()
        {
            let axis = code(settings, axis, i)?;
            let sign = settings.scalar(sign, 1.)?;
            if axis >= 3 || used[axis] || sign.abs() != 1. {
                return Err(bad());
            }
            basis[i][axis] = unit * sign;
            used[axis] = true;
        }
        Ok(Self {
            basis,
            offset: ZERO,
        })
    }

    pub fn geometric(node: &Node<'_>) -> Result<Self, String> {
        let turn = rotation(node.vector("GeometricRotation", ZERO)?, 0)?;
        let scale = checked(node.vector("GeometricScaling", ONE)?)?;
        Ok(Self {
            basis: scaled(turn, scale),
            offset: node.vector("GeometricTranslation", ZERO)?,
        })
    }

    fn apply(self, v: V) -> V {
        add(self.offset, direction(self.basis, v))
    }

    pub fn compose(self, child: Self) -> Self {
        Self {
            basis: mul(self.basis, child.basis),
            offset: self.apply(child.offset),
        }
    }

    fn check(self) -> Result<Self, String> {
        if self
            .basis
            .iter()
            .flatten()
            .chain(&self.offset)
            .all(|n| n.is_finite() && n.abs() <= 1.0e18)
        {
            Ok(self)
        } else {
            Err(bad())
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct World {
    pub pose: Affine,
    rotation: Matrix,
    local_scale: V,
}

impl World {
    pub const ROOT: Self = Self {
        pose: Affine::IDENTITY,
        rotation: IDENTITY,
        local_scale: ONE,
    };

    pub fn child(self, node: &Node<'_>) -> Result<Self, String> {
        let translation = node.vector("Lcl Translation", ZERO)?;
        let angles = node.vector("Lcl Rotation", ZERO)?;
        let scale = checked(node.vector("Lcl Scaling", ONE)?)?;
        let local = if node.scalar("RotationActive", 1.)? != 0. {
            let pre = rotation(node.vector("PreRotation", ZERO)?, 0)?;
            let post = rotation(node.vector("PostRotation", ZERO)?, 0)?;
            let angles = rotation(angles, code(node, "RotationOrder", 0)?)?;
            mul(mul(pre, angles), transpose(post))
        } else {
            rotation(angles, 0)?
        };
        let rp = node.vector("RotationPivot", ZERO)?;
        let sp = node.vector("ScalingPivot", ZERO)?;
        // T Roff Rp PreR R PostR^-1 Rp^-1 Soff Sp S Sp^-1.
        let from_scale = add(
            node.vector("ScalingOffset", ZERO)?,
            sub(sp, [0, 1, 2].map(|i| sp[i] * scale[i])),
        );
        let shifted = add(rp, direction(local, sub(from_scale, rp)));
        let offset = self.pose.apply(add(
            add(translation, node.vector("RotationOffset", ZERO)?),
            shifted,
        ));
        let rotation = mul(self.rotation, local);
        let basis = match code(node, "InheritType", 0)? {
            1 => mul(self.pose.basis, local), // RSrs
            inherit @ (0 | 2) => {
                let mut stretch = mul(transpose(self.rotation), self.pose.basis);
                if inherit == 2 {
                    // Rrs compensates for the immediate parent's local scale.
                    stretch = scaled(stretch, self.local_scale.map(f64::recip));
                }
                mul(rotation, stretch) // RrSs
            }
            _ => return Err(bad()),
        };
        Ok(Self {
            pose: Affine {
                basis: scaled(basis, scale),
                offset,
            }
            .check()?,
            rotation,
            local_scale: scale,
        })
    }
}

pub(super) struct Frame {
    pose: Affine,
    normals: Matrix,
    pub mirrored: bool,
}

impl Frame {
    pub fn new(pose: Affine) -> Result<Self, String> {
        let [x, y, z] = pose.check()?.basis;
        let cofactors = [cross(y, z), cross(z, x), cross(x, y)];
        let det = dot(x, cofactors[0]);
        if !det.is_finite() || det == 0. {
            return Err(bad());
        }
        // Normalizing cancels the magnitude of the inverse determinant.
        let normals = scaled(cofactors, [det.signum(); 3]);
        Ok(Self {
            pose,
            normals,
            mirrored: det < 0.,
        })
    }

    pub fn point(&self, v: V) -> Result<[f32; 3], String> {
        let v = self.pose.apply(v);
        if v.iter().any(|n| !n.is_finite() || n.abs() > 1.0e12) {
            return Err(bad());
        }
        Ok(v.map(|n| n as f32))
    }

    pub fn normal(&self, v: V) -> Result<[f32; 3], String> {
        unit(direction(self.normals, v)).ok_or_else(|| tr!("model-fbx-layer"))
    }
}

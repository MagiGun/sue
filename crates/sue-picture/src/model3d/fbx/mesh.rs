//! FBX polygon ends are bitwise-complemented control-point indices.
//! Layers can address a control point, a face or a specific face corner.
//! Resolve those addresses before triangulation changes their order.

use super::glb::{Batches, Vertex, Writer};
use super::read::{Array, Node};
use super::rig::Body;
use super::transform::{Frame, cross, sub, unit};
use super::{MAX_CORNERS, charge, large, triangulate};

fn bad() -> String {
    tr!("model-fbx-layer")
}

fn face_error() -> String {
    tr!("model-fbx-polygon")
}

enum Mapping {
    All,
    Point,
    Corner,
    Face,
}

struct Layer<'a> {
    mapping: Mapping,
    indices: Option<&'a Array<'a>>,
    data: &'a Array<'a>,
}

impl<'a> Layer<'a> {
    fn read(
        mesh: &'a Node<'a>,
        kind: &str,
        field: &str,
        width: usize,
    ) -> Result<Option<Self>, String> {
        let selected = mesh
            .child("Layer")
            .and_then(|root| {
                root.children.iter().find(|n| {
                    n.key == "LayerElement"
                        && n.child("Type").and_then(|t| t.string(0)) == Some(kind)
                })
            })
            .and_then(|entry| entry.child("TypedIndex"))
            .map(|n| n.integer(0))
            .transpose()?;
        let Some(layer) = mesh
            .children
            .iter()
            .find(|n| n.key == kind && selected.is_none_or(|id| n.integer(0).ok() == Some(id)))
        else {
            return if selected.is_some() {
                Err(bad())
            } else {
                Ok(None)
            };
        };
        let data = layer.child(field).ok_or_else(bad)?.array()?;
        if data.len() == 0 {
            return Ok(None);
        }
        if !data.len().is_multiple_of(width) {
            return Err(bad());
        }
        let mapping = match layer
            .child("MappingInformationType")
            .and_then(|n| n.string(0))
        {
            Some("AllSame") => Mapping::All,
            Some("ByPolygon") => Mapping::Face,
            Some("ByPolygonVertex") if field != "Materials" => Mapping::Corner,
            Some("ByVertice" | "ByVertex" | "ByControlPoint") if field != "Materials" => {
                Mapping::Point
            }
            _ => return Err(bad()),
        };
        let indices = match layer
            .child("ReferenceInformationType")
            .and_then(|n| n.string(0))
        {
            Some("Direct") | None => None,
            // Materials already contains indices into the model's OO links.
            Some("IndexToDirect" | "Index") if field == "Materials" => None,
            Some("IndexToDirect" | "Index") => {
                let index = if field == "UV" {
                    layer.child("UVIndex")
                } else {
                    layer
                        .child("NormalsIndex")
                        .or_else(|| layer.child("NormalIndex"))
                };
                Some(index.ok_or_else(bad)?.array()?)
            }
            _ => return Err(bad()),
        };
        Ok(Some(Self {
            data,
            mapping,
            indices,
        }))
    }

    fn index(&self, face: usize, corner: usize, point: usize) -> Result<usize, String> {
        let i = match self.mapping {
            Mapping::All => 0,
            Mapping::Point => point,
            Mapping::Corner => corner,
            Mapping::Face => face,
        };
        if let Some(indices) = self.indices {
            usize::try_from(indices.index(i).map_err(|_| bad())?).map_err(|_| bad())
        } else {
            Ok(i)
        }
    }

    fn values<const N: usize>(
        &self,
        face: usize,
        corner: usize,
        point: usize,
    ) -> Result<[f64; N], String> {
        self.data
            .vector(self.index(face, corner, point)?)
            .map_err(|_| bad())
    }
}

pub(super) struct Mesh<'a> {
    points: &'a Array<'a>,
    polygons: &'a Array<'a>,
    normals: Option<Layer<'a>>,
    uv: Option<Layer<'a>>,
    materials: Option<Layer<'a>>,
}

#[derive(Clone, Copy)]
struct Corner {
    from: u32,
    point: [f32; 3],
    uv: [f32; 2],
    normal: Option<[f32; 3]>,
}

impl<'a> Mesh<'a> {
    pub fn read(node: &'a Node<'a>) -> Result<Self, String> {
        let points = node.child("Vertices").ok_or_else(face_error)?.array()?;
        let polygons = node
            .child("PolygonVertexIndex")
            .ok_or_else(face_error)?
            .array()?;
        if !points.len().is_multiple_of(3) {
            return Err(face_error());
        }
        if polygons.len() > MAX_CORNERS || points.len() / 3 > MAX_CORNERS {
            return Err(large());
        }
        Ok(Self {
            points,
            polygons,
            normals: Layer::read(node, "LayerElementNormal", "Normals", 3)?,
            uv: Layer::read(node, "LayerElementUV", "UV", 2)?,
            materials: Layer::read(node, "LayerElementMaterial", "Materials", 1)?,
        })
    }

    fn material(&self, face: usize, slots: &[usize]) -> Result<Option<usize>, String> {
        let Some(layer) = &self.materials else {
            return Ok(slots.first().copied());
        };
        let index = layer
            .data
            .index(layer.index(face, 0, 0)?)
            .map_err(|_| bad())?;
        if index == -1 || (index == 0 && slots.is_empty()) {
            return Ok(None);
        }
        slots.get(index as usize).copied().map(Some).ok_or_else(bad)
    }

    pub fn count(&self) -> usize {
        self.points.len() / 3
    }

    pub fn write(
        &self,
        out: &mut Writer,
        name: &str,
        whole: Frame,
        body: &Body,
        slots: &[usize],
    ) -> Result<(), String> {
        // Points that move apart later stay apart, wherever they are now.
        let moving = !body.weights.is_empty() || !body.shapes.is_empty();
        charge(&mut out.work_left, self.polygons.len())?;
        let mut batches = Batches::new();
        let mut face = 0;
        let mut points = Vec::with_capacity(4);
        let mut corners = Vec::with_capacity(4);
        for i in 0..self.polygons.len() {
            if points.len() >= 4096 {
                return Err(large());
            }
            let raw = self.polygons.index(i).map_err(|_| face_error())?;
            let at = if raw < 0 { !raw } else { raw } as usize;
            let position = self.points.vector::<3>(at).map_err(|_| face_error())?;
            points.push(position);
            let frame = body.frames.get(at).unwrap_or(&whole);
            let uv = if let Some(layer) = &self.uv {
                let [u, v] = layer.values::<2>(face, i, at)?;
                if u.abs() > 1.0e6 || v.abs() > 1.0e6 {
                    return Err(bad());
                }
                [u as f32, (1. - v) as f32]
            } else {
                [0.; 2]
            };
            let normal = self
                .normals
                .as_ref()
                .map(|layer| frame.normal(layer.values(face, i, at)?))
                .transpose()?;
            corners.push(Corner {
                point: frame.point(position)?,
                uv,
                normal,
                from: if moving { at as u32 } else { 0 },
            });
            if raw >= 0 {
                continue;
            }
            out.reserve_face(points.len())?;
            // A face that crosses itself has no right triangles. Any do.
            let triangles = match triangulate::polygon(&points, &mut out.work_left) {
                Ok(triangles) => triangles,
                Err(error) if error == large() => return Err(error),
                Err(_) => (2..points.len()).map(|i| [0, i - 1, i]).collect(),
            };
            let material = self.material(face, slots)?;
            for mut triangle in triangles {
                if frame.mirrored {
                    triangle.swap(1, 2);
                }
                // One with no area shows nothing, also when it became so
                // because a tiny object was moved very far away.
                let [a, b, c] = triangle.map(|i| corners[i].point.map(f64::from));
                let Some(flat) = unit(cross(sub(b, a), sub(c, a))) else {
                    continue;
                };
                let batch = batches.entry(material).or_default();
                for i in triangle {
                    let Corner {
                        from,
                        point,
                        normal,
                        uv,
                    } = corners[i];
                    out.push(
                        batch,
                        Vertex {
                            from,
                            point,
                            normal: normal.unwrap_or(flat),
                            uv,
                        },
                    )?;
                }
            }
            points.clear();
            corners.clear();
            face += 1;
        }
        if !points.is_empty() {
            return Err(face_error());
        }
        out.mesh(name, batches, self.uv.is_some(), &whole, body)
    }
}

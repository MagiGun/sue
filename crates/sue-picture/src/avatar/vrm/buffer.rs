//! Aligned binary streams for the standalone VRM GLB.
//! <https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html#binary-gltf-layout>
use super::{Value, json, too_large};

const LIMIT: usize = 96 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Binary {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}
impl Binary {
    fn view(&mut self, size: usize, target: Option<u32>) -> Result<usize, String> {
        let start = self.bytes.len().next_multiple_of(4);
        if size == 0 || size > LIMIT.saturating_sub(start) {
            return Err(too_large());
        }
        self.bytes.try_reserve(size + 3).map_err(|_| too_large())?;
        self.bytes.resize(start, 0);
        let mut view = json!({"buffer":0,"byteOffset":start,"byteLength":size});
        if let Some(target) = target {
            view["target"] = target.into();
        }
        self.views.push(view);
        Ok(self.views.len() - 1)
    }
    pub(super) fn image(&mut self, png: &[u8]) -> Result<usize, String> {
        let id = self.view(png.len(), None)?;
        self.bytes.extend_from_slice(png);
        Ok(id)
    }
    fn accessor(&mut self, value: Value) -> usize {
        self.accessors.push(value);
        self.accessors.len() - 1
    }
    pub(super) fn floats<const N: usize>(
        &mut self,
        data: &[[f32; N]],
        bounds: bool,
    ) -> Result<usize, String> {
        let kind = match N {
            2 => "VEC2",
            3 => "VEC3",
            4 => "VEC4",
            16 => "MAT4",
            _ => return Err(too_large()),
        };
        let id = self.view(std::mem::size_of_val(data), (N != 16).then_some(34962))?;
        let mut lo = [f32::MAX; N];
        let mut hi = [f32::MIN; N];
        for row in data {
            for (i, n) in row.iter().copied().enumerate() {
                if !n.is_finite() {
                    return Err(tr!("avatar-invalid"));
                }
                self.bytes.extend(n.to_le_bytes());
                if bounds {
                    lo[i] = lo[i].min(n);
                    hi[i] = hi[i].max(n);
                }
            }
        }
        let mut item = json!({"bufferView":id,"componentType":5126,"count":data.len(),"type":kind});
        if bounds {
            item["min"] = json!(lo.as_slice());
            item["max"] = json!(hi.as_slice());
        }
        Ok(self.accessor(item))
    }
    pub(super) fn joints(&mut self, data: &[[u8; 4]]) -> Result<usize, String> {
        let id = self.view(data.len() * 4, Some(34962))?;
        self.bytes.extend_from_slice(data.as_flattened());
        Ok(self.accessor(
            json!({"bufferView":id,"componentType":5121,"count":data.len(),"type":"VEC4"}),
        ))
    }
    pub(super) fn triangles(&mut self, data: &[[u32; 3]]) -> Result<usize, String> {
        let flat = data.as_flattened();
        let narrow = flat.iter().all(|&i| i < u32::from(u16::MAX));
        let (width, kind) = if narrow { (2, 5123) } else { (4, 5125) };
        let id = self.view(flat.len() * width, Some(34963))?;
        for index in flat {
            self.bytes.extend_from_slice(&index.to_le_bytes()[..width]);
        }
        Ok(self.accessor(
            json!({"bufferView":id,"componentType":kind,"count":flat.len(),"type":"SCALAR"}),
        ))
    }
    pub(super) fn finish(mut self, mut doc: Value) -> Result<Vec<u8>, String> {
        doc["buffers"] = json!([{"byteLength":self.bytes.len()}]);
        doc["bufferViews"] = Value::Array(self.views);
        doc["accessors"] = Value::Array(self.accessors);
        let mut header = serde_json::to_vec(&doc).map_err(|_| too_large())?;
        header.resize(header.len().next_multiple_of(4), b' ');
        self.bytes.resize(self.bytes.len().next_multiple_of(4), 0);
        let len = 28 + header.len() + self.bytes.len();
        if len > LIMIT {
            return Err(too_large());
        }
        let mut result = Vec::new();
        result.try_reserve_exact(len).map_err(|_| too_large())?;
        result.extend(b"glTF");
        result.extend(2u32.to_le_bytes());
        result.extend((len as u32).to_le_bytes());
        for (tag, data) in [(b"JSON", header), (b"BIN\0", self.bytes)] {
            result.extend((data.len() as u32).to_le_bytes());
            result.extend(*tag);
            result.extend(data);
        }
        Ok(result)
    }
}

//! Sample native curves and return geometry in the same space as the
//! exported output frame. Sampling does not require a canvas render.
use super::*;
use std::collections::BTreeSet;
use sue_model::Animation;
use sue_paint::composite::FrameView;

const PAGE: usize = 80;
const LABELS: [&str; 7] = ["x", "y", "scale", "angle", "pivot_x", "pivot_y", "opacity"];

impl Shot<'_> {
    fn corners(&self, [a, b, c, d, tx, ty]: [f32; 6]) -> [[f32; 2]; 4] {
        let [x, y, w, h] = self.output.rect().map(|n| n as f32);
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            .map(|[u, v]| [a * u + b * v + tx, c * u + d * v + ty])
    }

    fn item(&self, id: EntityId, frame: Option<&FrameView>) -> Answer {
        let entity = self.arena.get_by_id(id).map_err(err)?;
        let values = camera::values(self.arena, id, self.time, self.canvas);
        let view = Camera::from_values(&values);
        let style = picture::LayerStyle::of(entity);
        let opacity = frame
            .and_then(|f| f.opacity_of(id))
            .unwrap_or(style.opacity);
        let map = frame
            .and_then(|f| f.warp(self.arena, id))
            .unwrap_or_else(|| view.map(self.canvas));
        let parents = doc::folders_around(self.arena, id);
        let hidden = frame.is_some_and(|f| {
            f.hidden.contains(&id) || parents.iter().any(|p| f.hidden.contains(p))
        });
        let mut keyed = json!({});
        if let (Some(time), Some(animation)) = (self.time, entity.ext::<Animation>()) {
            for (channel, label) in camera::VALUES.into_iter().zip(LABELS) {
                if let Some(curve) = animation.channel(channel)
                    && let Ok(k) = curve.keys().binary_search_by_key(&time, |key| key.time)
                {
                    keyed[label] = Ease::of(curve.keys()[k].interpolation).name().into();
                }
            }
        }
        let blocked = self.writable(id).err();
        Ok(json!({
            "id":id.to_string(), "name":entity.name(),
            "members":self.arena.relations().targets(id, doc::MEMBER).len(),
            "folder":parents.first().map(|p|p.to_string()),
            "visible":style.visible, "opacity":opacity, "timeline_hidden":hidden,
            "editable":blocked.is_none(), "blocked":blocked,
            "can_key":blocked.is_none() && self.time.is_some(),
            "x":view.center[0], "y":view.center[1], "scale":view.scale,
            "angle":view.angle.to_degrees(), "pivot":[values[4],values[5]],
            "position":[values[0],values[1]], "output_quad":self.corners(map), "keyed":keyed
        }))
    }

    // A folder can also carry ordinary layer keys. List only editable
    // camera instants, without rounding an off-grid key onto a frame.
    fn key_frames(&self, id: EntityId) -> BTreeSet<u32> {
        let mut frames = BTreeSet::new();
        if let Some(seq) = anim::timeline(self.arena, self.picture)
            && let Ok(entity) = self.arena.get_by_id(id)
            && let Some(animation) = entity.ext::<Animation>()
        {
            let length = anim::length(self.arena, self.picture);
            for curve in camera::VALUES
                .iter()
                .filter_map(|name| animation.channel(name))
            {
                for key in curve.keys() {
                    if let Ok(frame) = u32::try_from(anim::frame_index(key.time, seq.rate))
                        && frame < length
                        && camera::time_of(frame, seq.rate) == key.time
                    {
                        frames.insert(frame);
                    }
                }
            }
        }
        frames
    }

    pub(super) fn report(&self, target: Option<EntityId>, offset: usize) -> Answer {
        let seq = anim::timeline(self.arena, self.picture);
        // Share the exporter's composed folder transforms across the page.
        let view = anim::frame_view(self.arena, self.picture, self.frame, None, Some(true));
        let mut result = json!({
            "picture":self.picture.to_string(), "frame":self.frame, "fps":seq.map(anim::fps),
            "frames":seq.map_or(1, |_| anim::length(self.arena, self.picture)),
            "canvas_size":self.canvas, "size":self.output.size, "output_rect":self.output.rect(),
            "output_locked":!self.cameras.is_empty(), "camera_count":self.cameras.len()
        });
        let next = offset.saturating_add(PAGE);
        if let Some(id) = target {
            result["camera"] = id.to_string().into();
            result["layer"] = id.to_string().into();
            result["item"] = self.item(id, view.as_ref())?;
            let frames = self.key_frames(id);
            result["key_count"] = frames.len().into();
            if next < frames.len() {
                result["next_offset"] = next.into();
            }
            result["key_frames"] = json!(
                frames
                    .into_iter()
                    .skip(offset)
                    .take(PAGE)
                    .collect::<Vec<_>>()
            );
        } else {
            if next < self.cameras.len() {
                result["next_offset"] = next.into();
            }
            result["cameras"] = Json::Array(
                self.cameras
                    .iter()
                    .skip(offset)
                    .take(PAGE)
                    .map(|&id| self.item(id, view.as_ref()))
                    .collect::<Result<_, _>>()?,
            );
        }
        Ok(result)
    }
}

//! Match an iris to a mask using coverage in the original artwork.
//! A thin outline can enclose the whole iris without covering its ink.
use super::{EntityId, Rig, Studio};
use crate::avatar::Role;

fn sclera(role: Role) -> Option<Role> {
    match role {
        Role::IrisL => Some(Role::EyeL),
        Role::IrisR => Some(Role::EyeR),
        _ => None,
    }
}

impl Studio {
    /// Check both eyes on the export panel without re-scanning any pixels.
    #[must_use]
    pub fn paired_eyes(&self, rig: &Rig) -> bool {
        let mut left = false;
        let mut right = false;
        for (i, info) in self.info.iter().enumerate() {
            let Some(role) = rig.part(info.layer).and_then(|p| sclera(p.role)) else {
                continue;
            };
            if self.puppet.parts[i]
                .clip_to
                .and_then(|j| rig.part(self.info[j].layer))
                .is_none_or(|p| p.role != role)
            {
                return false;
            }
            left |= role == Role::EyeL;
            right |= role == Role::EyeR;
        }
        left && right
    }

    /// Suggest a matching base using the amount of visible iris ink.
    /// Existing artist masks and layers used as a mask stay untouched.
    #[must_use]
    pub fn eye_clips(&self, rig: &Rig) -> Vec<(EntityId, EntityId)> {
        let mut suggestions = Vec::new();
        for (i, item) in self.info.iter().enumerate() {
            let Some(iris) = rig.part(item.layer) else {
                continue;
            };
            let Some(needed) = sclera(iris.role) else {
                continue;
            };
            if iris.clip.is_some() || self.puppet.parts.iter().any(|p| p.clip_to == Some(i)) {
                continue;
            }
            // A higher layer wins only when it covers just as much ink.
            let best = self.info[..i]
                .iter()
                .enumerate()
                .filter(|(j, base)| {
                    self.puppet.parts[*j].opacity > 0.
                        && rig
                            .part(base.layer)
                            .is_some_and(|p| p.role == needed && p.clip.is_none())
                })
                .map(|(j, base)| (self.coverage(i, j), base.layer))
                .max_by_key(|(score, _)| *score);
            if let Some((score, base)) = best
                && score > 0
            {
                // Leave a marginal overlap for the artist. A few stray
                // pixels in an outline should not hide most of the eye.
                let mass: u64 = self.textures[i]
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| u64::from(p[3]))
                    .sum();
                if 4 * score >= mass * 255 {
                    suggestions.push((item.layer, base));
                }
            }
        }
        suggestions
    }

    fn coverage(&self, iris: usize, base: usize) -> u64 {
        let [l, t, r, b] = self.info[iris].bounds;
        let [x, y, right, bottom] = self.info[base].bounds;
        let start = l.max(x);
        let end = r.min(right);
        if start >= end {
            return 0;
        }
        let mut sum = 0;
        for row in t.max(y)..b.min(bottom) {
            let i = (row - t) * (r - l) + (start - l);
            let j = (row - y) * (right - x) + (start - x);
            let bytes = ((end - start) * 4) as usize;
            let ink = &self.textures[iris].rgba[(i as usize * 4)..][..bytes];
            let mask = &self.textures[base].rgba[(j as usize * 4)..][..bytes];
            for (a, b) in ink.as_chunks::<4>().0.iter().zip(mask.as_chunks::<4>().0) {
                sum += u64::from(a[3]) * u64::from(b[3]);
            }
        }
        sum
    }
}

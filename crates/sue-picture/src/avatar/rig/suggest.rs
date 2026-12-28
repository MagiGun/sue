//! Conservative suggestions based on familiar layer names. Names are only
//! consulted on request. The saved rig binds to the actual drawings.
use super::{Pose, Rig, Role, Setup, eligible};
use crate::doc;
use sue_core::{Arena, EntityId};

impl Role {
    /// Recognize descriptive layer names, including common PSD suffixes.
    #[must_use]
    pub fn suggest(name: &str) -> Option<Self> {
        use Role::*;
        let mut text = String::new();
        let mut prev = false;
        for c in name.chars() {
            if prev && c.is_uppercase() {
                text.push(' ');
            }
            text.extend(c.to_lowercase());
            prev = c.is_lowercase();
        }
        let tokens: Vec<_> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect();
        let joined = tokens.join("");
        let term = |words: &[&str]| words.iter().any(|s| tokens.contains(s));
        let has = |words: &[&str]| words.iter().any(|s| joined.contains(s));
        let left = term(&["l", "lt", "left", "左"])
            || has(&[
                "左", "lefteye", "leftiris", "leftbrow", "leftlash", "leftear",
            ]);
        let right = term(&["r", "rt", "right", "右"])
            || has(&[
                "右",
                "righteye",
                "rightiris",
                "rightbrow",
                "rightlash",
                "rightear",
            ]);
        let side = |l, r| match (left, right) {
            (true, false) => Some(l),
            (false, true) => Some(r),
            _ => None,
        };
        let eyes = term(&["eye", "eyes", "sclera", "eyewhite"])
            || has(&["白目", "目", "eyewhite", "lefteye", "righteye"]);
        if term(&[
            "ignore",
            "reference",
            "layout",
            "paper",
            "background",
            "backdrop",
            "bg",
            "guide",
            "guides",
            "sketch",
        ]) || has(&["下描", "下書", "ラフ", "用紙", "背景"])
        {
            return Some(Ignore);
        }
        if term(&["blink", "wink", "shut"])
            || has(&["閉じ目", "目閉", "まばたき", "closedeye", "eyeclosed"])
            || (eyes && term(&["closed", "close"]))
        {
            return side(BlinkL, BlinkR);
        }
        if has(&["eyebrow", "眉"]) || term(&["brow", "brows"]) {
            return side(BrowL, BrowR);
        }
        if has(&["iris", "pupil", "瞳", "黒目", "目玉"])
            || (eyes && term(&["light", "highlight", "shine", "sparkle"]))
        {
            return side(IrisL, IrisR);
        }
        if term(&["lash", "lashes", "lid", "lids", "liner"])
            || has(&["eyelash", "eyelid", "eyeliner", "まつげ", "まぶた", "睫"])
        {
            return side(LashesL, LashesR);
        }
        if eyes {
            return side(EyeL, EyeR);
        }
        if has(&["earring", "pendant", "ピアス", "イヤリング"]) {
            return side(EarringL, EarringR).or(Some(Ribbon));
        }
        if term(&["ear", "ears"]) || has(&["耳", "leftear", "rightear"]) {
            return side(EarL, EarR);
        }
        if has(&["mouth", "口", "くち"]) || term(&["lip", "lips", "teeth", "tongue", "smile"]) {
            return Some(if has(&["open", "teeth", "tongue", "開", "あけ"]) {
                MouthOpen
            } else if has(&["smile", "grin", "笑"]) && !has(&["closed"]) {
                MouthSmile
            } else {
                MouthClosed
            });
        }
        if has(&[
            "backhair",
            "hairback",
            "rearhair",
            "hairrear",
            "ponytail",
            "pigtail",
            "後ろ髪",
            "後髪",
            "うしろ髪",
            "襟足",
        ]) {
            return Some(BackHair);
        }
        if has(&["bang", "fringe", "前髪"]) {
            return Some(Bangs);
        }
        if has(&["hair", "braid", "髪", "毛束"]) || term(&["lock", "locks"]) {
            return side(SideHairL, SideHairR).or(Some(Head));
        }
        if has(&["beret", "crown", "headband", "帽子", "王冠"]) || term(&["hat", "cap", "headwear"])
        {
            return Some(Hat);
        }
        if has(&["ribbon", "scarf", "リボン"]) || term(&["tie", "bow"]) {
            return Some(Ribbon);
        }
        if has(&["badge", "brooch", "ブローチ"]) || term(&["pin", "pins"]) {
            return Some(Badge);
        }
        if has(&["cheek", "blush", "頬", "ほお"]) {
            return Some(Cheeks);
        }
        if has(&["nose", "鼻"]) {
            return Some(Nose);
        }
        if has(&["neck", "首"]) {
            return Some(Neck);
        }
        if has(&["face", "顔", "輪郭"]) {
            return Some(Face);
        }
        if has(&["head", "頭"]) {
            return Some(Head);
        }
        if has(&["chest", "bust", "胸"]) {
            return Some(Chest);
        }
        if has(&[
            "body", "shoulder", "torso", "coat", "blouse", "sleeve", "shirt", "apron", "uniform",
            "衣装", "肩", "体", "胴", "上着",
        ]) || term(&["arm", "arms", "forearm", "forearms"])
        {
            return Some(Body);
        }
        None
    }
}

impl Rig {
    /// Use the layer order and common part names as a non-destructive starting point.
    #[must_use]
    pub fn suggest(arena: &Arena, picture: EntityId) -> Self {
        let mut parts = Vec::new();
        let mut bases = std::collections::HashMap::new();
        for (layer, info) in eligible(arena, picture) {
            let folders = doc::folders_around(arena, layer);
            let parent = folders.first().copied();
            let mut name = info.name.clone();
            let mut matched = Role::suggest(&name);
            let mut visible = info.style.visible;
            let mut excluded = info.style.draft || matched == Some(Role::Ignore);
            let mut mouth_state = None;
            for &folder in &folders {
                if let Ok(entity) = arena.get_by_id(folder) {
                    let style = sue_model::picture::LayerStyle::of(entity);
                    visible &= style.visible;
                    let group = Role::suggest(entity.name());
                    excluded |= style.draft
                        || group == Some(Role::Ignore)
                        || crate::anim::is_animation_folder(arena, folder);
                    if let Some(state @ (Role::MouthOpen | Role::MouthSmile)) = group {
                        mouth_state.get_or_insert(state);
                    }
                    if matched.is_none() {
                        name.push(' ');
                        name.push_str(entity.name());
                        matched = Role::suggest(&name);
                    }
                }
            }
            // "Lips" and "Teeth" in an expression folder belong to
            // that drawing. A nearby named state beats a generic leaf.
            if let Some(state) = mouth_state
                && matches!(
                    matched,
                    None | Some(Role::MouthClosed | Role::MouthOpen | Role::MouthSmile)
                )
            {
                matched = Some(state);
            }
            let alternate = matches!(
                matched,
                Some(Role::BlinkL | Role::BlinkR | Role::MouthOpen | Role::MouthSmile)
            );
            let role = if excluded || (!visible && !alternate) {
                Role::Ignore
            } else {
                matched.unwrap_or(Role::Static)
            };
            let mut part = Setup::new(layer, role);
            if info.style.clip {
                part.clip = bases.get(&parent).copied();
                if part.clip.is_none() {
                    part.role = Role::Ignore;
                }
            } else if role == Role::Ignore {
                bases.remove(&parent);
            } else {
                bases.insert(parent, layer);
            }
            parts.push(part);
        }
        Self {
            parts,
            sort: false,
            head: None,
            pose: Pose::default(),
            expressions: Vec::new(),
            take: super::Take::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Role;
    #[test]
    fn recognizes_layers_without_guessing_the_eye_side() {
        for (name, role) in [
            ("Rear hair", Role::BackHair),
            ("Hair_Back", Role::BackHair),
            ("Eye.L", Role::EyeL),
            ("iris R light", Role::IrisR),
            ("Eyelash (right)", Role::LashesR),
            ("closed mouth", Role::MouthClosed),
            ("前髪", Role::Bangs),
            ("右眉", Role::BrowR),
            ("左目閉じ", Role::BlinkL),
            ("右目 白目", Role::EyeR),
            ("口 開", Role::MouthOpen),
            ("Sketch", Role::Ignore),
            ("Side hair-L", Role::SideHairL),
            ("Neck shadow", Role::Neck),
        ] {
            assert_eq!(Role::suggest(name), Some(role), "{name}");
        }
        assert_eq!(Role::suggest("Eye"), None);
        assert_eq!(Role::suggest("Layer 14"), None);
        for text in [
            "solid R",
            "clip",
            "pink",
            "warm",
            "hatch",
            "cape",
            "block L",
            "Eye bright",
        ] {
            assert_eq!(Role::suggest(text), None, "{text}");
        }
        assert_eq!(Role::suggest("LeftEyeClosed"), Some(Role::BlinkL));
        assert_eq!(Role::suggest("Lips smile"), Some(Role::MouthSmile));
    }
}

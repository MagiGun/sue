//! Parse proposals into a local rig. Keep pixel units at the boundary and
//! leave all shape generation, interpolation and durable validation to Paint.
use super::*;
use std::collections::HashSet;

fn number(v: &Json, name: &str, lo: f64, hi: f64) -> Result<f32, String> {
    v.as_f64()
        .filter(|n| (lo..=hi).contains(n))
        .map(|n| n as f32)
        .ok_or_else(|| format!("Supply {name} as a number from {lo} to {hi}."))
}

fn flag(v: &Json, name: &str) -> Result<bool, String> {
    v.get(name).map_or(Ok(false), |value| {
        value
            .as_bool()
            .ok_or_else(|| format!("Use true or false for {name}."))
    })
}

fn pair<'a>(v: &'a Json, field: &str) -> Result<&'a [Json], String> {
    v.as_array()
        .filter(|a| a.len() == 2)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Use a pair [x,y] for {field}."))
}

fn fraction(v: &Json, field: &str, length: u32, lo: f64, hi: f64) -> Result<f32, String> {
    let side = f64::from(length);
    // Normalize before narrowing so a valid minimum pin radius is not
    // rounded below the model's lower bound on an odd-sized picture.
    let value = v
        .as_f64()
        .filter(|n| (lo * side..=hi * side).contains(n))
        .ok_or_else(|| format!("Use {field} in pixels from {} to {}.", lo * side, hi * side))?;
    Ok((value / side) as f32)
}

fn point(v: &Json, field: &str, size: [u32; 2], lo: f64, hi: f64) -> Result<[f32; 2], String> {
    let p = pair(v, field)?;
    Ok([
        fraction(&p[0], field, size[0], lo, hi)?,
        fraction(&p[1], field, size[1], lo, hi)?,
    ])
}

fn pins(v: &Json, [w, h]: [u32; 2]) -> Result<Vec<Pin>, String> {
    let items = v
        .as_array()
        .filter(|p| p.len() <= avatar::MAX_PINS)
        .ok_or_else(|| format!("Supply up to {} pins or [] to clear.", avatar::MAX_PINS))?;
    items
        .iter()
        .map(|p| {
            fields(p, &["position", "shift", "radius"])?;
            Ok(Pin {
                position: point(&p["position"], "pin position", [w, h], -1., 2.)?,
                shift: point(&p["shift"], "pin shift", [w, h], -2., 2.)?,
                radius: fraction(&p["radius"], "pin radius", w.min(h), 0.001, 3.)?,
            })
        })
        .collect()
}

impl Draft {
    pub(super) fn adjust(&mut self, arena: &Arena, a: &Json) -> Result<(), String> {
        if let Some(sort) = a["sort"].as_bool() {
            self.rig.sort = sort;
        }
        if let Some(head) = a.get("head") {
            self.rig.head = if head.is_null() {
                None
            } else {
                let rect = head
                    .as_array()
                    .filter(|v| v.len() == 4)
                    .ok_or("Use head [left,top,right,bottom] in pixels or null for automatic.")?;
                let mut bounds = [0.; 4];
                for (i, v) in rect.iter().enumerate() {
                    bounds[i] = fraction(v, "head coordinate", self.size[i % 2], -1., 2.)?;
                }
                let [l, t, r, b] = bounds;
                if r - l < 0.01 || b - t < 0.01 {
                    return Err("Head width and height must each cover at least 1% of that canvas dimension.".into());
                }
                Some(bounds)
            };
        }
        if let Some(items) = a.get("bindings") {
            let items = items
                .as_array()
                .filter(|v| (1..=avatar::MAX_PARTS).contains(&v.len()))
                .ok_or_else(|| format!("Supply 1 to {} layer bindings.", avatar::MAX_PARTS))?;
            let mut seen = HashSet::new();
            for (i, item) in items.iter().enumerate() {
                self.bind(arena, item, &mut seen)
                    .map_err(|e| format!("bindings[{i}] {e}"))?;
            }
        }
        if let Some(forms) = a.get("forms") {
            let forms = forms
                .as_array()
                .filter(|v| (1..=avatar::MAX_FORMS).contains(&v.len()))
                .ok_or_else(|| format!("Supply 1 to {} keyforms.", avatar::MAX_FORMS))?;
            let mut seen = HashSet::new();
            for (i, item) in forms.iter().enumerate() {
                self.shape(arena, item, &mut seen)
                    .map_err(|e| format!("forms[{i}] {e}"))?;
            }
        }
        self.pose(a)?;
        self.expressions(a)
    }

    fn bind(
        &mut self,
        arena: &Arena,
        item: &Json,
        seen: &mut HashSet<EntityId>,
    ) -> Result<(), String> {
        fields(
            item,
            &[
                "layer", "role", "strength", "pivot", "clip", "grid", "replace",
            ],
        )?;
        let layer = self.member(arena, item, "layer")?;
        if !seen.insert(layer) {
            return Err("Combine changes for this layer into one binding.".into());
        }
        let clip = match item.get("clip") {
            None => None,
            Some(Json::Null) => Some(None),
            Some(_) => {
                let base = self.member(arena, item, "clip")?;
                if base == layer {
                    return Err("A part cannot clip to itself. Choose an earlier base.".into());
                }
                Some(Some(base))
            }
        };
        let part = self.rig.part_mut(layer).ok_or("Missing layer binding.")?;
        let role = match item.get("role") {
            Some(v) => v
                .as_str()
                .and_then(Role::named)
                .ok_or("Choose a role ID from sue_avatar list.")?,
            None => part.role,
        };
        let replace = flag(item, "replace")?;
        if role == Role::Ignore {
            if item.get("role").is_none() {
                return Err(
                    "Assign a role to this ignored layer before changing its settings.".into(),
                );
            }
            fields(item, &["layer", "role", "replace"])?;
            if replace {
                *part = Setup::new(layer, role);
            } else {
                part.role = role;
            }
            return Ok(());
        }
        if replace
            || !["role", "strength", "pivot", "grid", "clip"]
                .iter()
                .any(|k| item.get(*k).is_some())
        {
            return Err(
                "Choose a role or binding setting. Use replace only when ignoring a part.".into(),
            );
        }
        part.role = role;
        if let Some(base) = clip {
            part.clip = base;
        }
        if let Some(v) = item.get("strength") {
            part.strength = number(v, "strength", 0., 2.)?;
        }
        if let Some(v) = item.get("pivot") {
            part.pivot = if v.is_null() {
                None
            } else {
                Some(point(v, "pivot", self.size, -1., 2.)?)
            };
        }
        if let Some(v) = item.get("grid") {
            part.grid = v
                .as_u64()
                .filter(|n| *n == 0 || (2..=24).contains(n))
                .ok_or("Use grid 0 for automatic or an integer from 2 to 24.")?
                as u8;
        }
        Ok(())
    }

    fn shape(
        &mut self,
        arena: &Arena,
        item: &Json,
        seen: &mut HashSet<(EntityId, Channel, usize)>,
    ) -> Result<(), String> {
        fields(
            item,
            &[
                "layer", "channel", "stop", "shift", "scale", "angle", "opacity", "pins", "remove",
                "replace",
            ],
        )?;
        let layer = self.member(arena, item, "layer")?;
        let part = self.rig.part_mut(layer).ok_or("Missing layer binding.")?;
        if part.role == Role::Ignore {
            return Err("Assign a role before adding a keyform to an ignored layer.".into());
        }
        let channel = item["channel"]
            .as_str()
            .and_then(Channel::named)
            .ok_or("Choose a control ID from sue_avatar list.")?;
        let stop = item["stop"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < channel.axis().len())
            .ok_or_else(|| {
                format!(
                    "Use a zero-based stop index into {} {:?}.",
                    channel.id(),
                    channel.axis()
                )
            })?;
        if !seen.insert((layer, channel, stop)) {
            return Err("Use one entry per layer, channel and stop.".into());
        }
        let existing = part.form(channel, stop);
        if flag(item, "remove")? {
            fields(item, &["layer", "channel", "stop", "remove"])?;
            if existing.is_none() {
                return Err("No custom form at that stop. Inspect the layer first.".into());
            }
            part.forms
                .retain(|f| f.channel != channel || f.stop != stop);
            return Ok(());
        }
        match (existing.is_some(), flag(item, "replace")?) {
            (true, false) => {
                return Err(
                    "This stop has a custom form. Inspect it, then use replace:true to edit."
                        .into(),
                );
            }
            (false, true) => {
                return Err("That custom form does not exist. Omit replace to create one.".into());
            }
            _ => {}
        }
        if !["shift", "scale", "angle", "opacity", "pins"]
            .iter()
            .any(|k| item.get(*k).is_some())
        {
            return Err("Set a shift, scale, angle, opacity or pins for the form.".into());
        }
        let mut form = existing
            .cloned()
            .unwrap_or_else(|| Keyform::new(channel, stop));
        if let Some(v) = item.get("shift") {
            form.shift = point(v, "shift", self.size, -2., 2.)?;
        }
        if let Some(v) = item.get("scale") {
            let p = pair(v, "scale")?;
            form.scale = [
                number(&p[0], "scale X", 0.01, 5.)?,
                number(&p[1], "scale Y", 0.01, 5.)?,
            ];
        }
        if let Some(v) = item.get("angle") {
            form.angle = number(v, "angle", -180., 180.)?;
        }
        if let Some(v) = item.get("opacity") {
            form.opacity = if v.is_null() {
                None
            } else {
                Some(number(v, "opacity", 0., 1.)?)
            };
        }
        if let Some(v) = item.get("pins") {
            form.pins = pins(v, self.size)?;
        }
        part.set_form(form)
    }

    pub(super) fn pose(&mut self, a: &Json) -> Result<(), String> {
        self.rig.pose = self.resolve_pose(a, self.rig.pose)?;
        Ok(())
    }

    pub(super) fn resolve_pose(&self, a: &Json, base: Pose) -> Result<Pose, String> {
        let rig = &self.rig;
        for field in ["quick", "recall"] {
            if a.get(field).is_some_and(|v| !v.is_string()) {
                return Err(format!("Use a string for {field}."));
            }
        }
        let mut pose = match (a["quick"].as_str(), a["recall"].as_str()) {
            (Some(_), Some(_)) => {
                return Err("Choose either quick or recall as the starting pose.".into());
            }
            (Some(id), None) => Pose::expression(
                Expression::ALL
                    .into_iter()
                    .find(|e| e.id() == id)
                    .ok_or("Choose a built-in expression ID from sue_avatar list.")?,
            ),
            (None, Some(name)) => rig
                .expressions
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, p)| *p)
                .ok_or("No expression by that exact name. Check expressions on inspect.")?,
            (None, None) => base,
        };
        if let Some(v) = a.get("pose") {
            let values = v
                .as_object()
                .filter(|v| !v.is_empty())
                .ok_or("Set one or more pose controls.")?;
            for (key, value) in values {
                let c = Channel::named(key)
                    .ok_or_else(|| format!("Unknown control {key}. See sue_avatar list."))?;
                let axis = c.axis();
                let n = number(
                    value,
                    key,
                    f64::from(axis[0]),
                    f64::from(axis[axis.len() - 1]),
                )?;
                pose.set(c, n);
            }
        }
        if let Some(v) = a.get("perform") {
            fields(v, &["seconds", "follow", "talk"])?;
            let seconds = number(&v["seconds"], "seconds", 0., 86400.)?;
            let target = v
                .get("follow")
                .map(|p| point(p, "follow", self.size, 0., 1.))
                .transpose()?
                .map(|p| p.map(|n| 2. * n - 1.));
            let talk = v
                .get("talk")
                .map_or(Ok(0.), |n| number(n, "talk", 0., 1.))?;
            pose = pose.performed(seconds, target, talk);
        }
        Ok(pose)
    }

    fn expressions(&mut self, a: &Json) -> Result<(), String> {
        let save = a["save_expression"].as_str();
        let remove = a["remove_expression"].as_str();
        let replace = flag(a, "replace_expression")?;
        if (save.is_some() && remove.is_some()) || (replace && save.is_none()) {
            return Err("Choose save_expression or remove_expression. Only saving takes replace_expression.".into());
        }
        let Some(name) = save.or(remove) else {
            return Ok(());
        };
        if name.chars().count() > 80 || name.trim().is_empty() || name.chars().any(char::is_control)
        {
            return Err(
                "Use a nonempty expression name up to 80 characters without control characters."
                    .into(),
            );
        }
        let entries = &mut self.rig.expressions;
        let index = entries.iter().position(|(n, _)| n == name);
        if remove.is_some() {
            entries.remove(index.ok_or("No expression by that exact name. Check inspect first.")?);
        } else if let Some(i) = index {
            if !replace {
                return Err(
                    "Expression already exists. Confirm with replace_expression:true.".into(),
                );
            }
            entries[i].1 = self.rig.pose;
        } else if replace {
            return Err("No such saved expression. Omit replace_expression to create one.".into());
        } else if entries.len() >= avatar::MAX_EXPRESSIONS {
            return Err(format!(
                "Up to {} expressions. Remove one before adding another.",
                avatar::MAX_EXPRESSIONS
            ));
        } else {
            entries.push((name.to_owned(), self.rig.pose));
        }
        Ok(())
    }
}

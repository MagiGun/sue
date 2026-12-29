//! Use the live applet catalog and accessible controls, including
//! features that do not yet have their own parameterized agent tool.
mod flags;
mod modal;

use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};
use std::time::Duration;

/// AccessKit names static labels by their value. Do not take a text
/// field's contents or other control values as accessible names.
fn readable_label(node: &egui::accesskit::Node) -> Option<&str> {
    let name = node.label().filter(|s| !s.trim().is_empty());
    match node.role() {
        egui::Role::Label => name.or_else(|| node.value()),
        _ => name,
    }
    .map(str::trim)
    .filter(|s| !s.is_empty())
}

/// Keep captures within a four-megapixel budget even on CPU-only agents.
fn viewport(args: &Json) -> Result<[u32; 2], String> {
    let side = |name: &str| {
        args[name]
            .as_u64()
            .filter(|n| (240..=2560).contains(n))
            .map(|n| n as u32)
            .ok_or_else(|| format!("Choose {name} from 240 through 2560."))
    };
    let size = [side("width")?, side("height")?];
    if size[0] * size[1] > 4 * 1024 * 1024 {
        return Err("Use a viewport up to 4 megapixels.".into());
    }
    Ok(size)
}

pub(super) struct Control {
    label: String,
    role: String,
    rect: Rect,
    enabled: bool,
    flags: flags::Flags,
}

pub(super) fn tool_spec() -> Tool {
    tool(
        "sue_ui",
        "List, hover or interact with live controls. List can filter by state. Active means selected or switched on. Focus, selection, toggle and expansion are optional. Label rows include visible static text for reading. Set the private viewport with width, height and optional interface and mode for Studio, tablet or phone layouts. Use control IDs from the latest listing, or absolute viewport coordinates. Search again after a change. Key names use egui spelling such as Enter and Escape.",
        json!({
            "action":{"enum":["list","click","hover","leave","drag","key","text","scroll","wait","viewport"]},
            "width":{"type":"integer","minimum":240,"maximum":2560},"height":{"type":"integer","minimum":240,"maximum":2560},
            "interface":{"enum":["auto","desktop","tablet","phone"]},"mode":{"enum":["simple","studio"]},
            "query":{"type":"string"},"offset":{"type":"integer","minimum":0},
            "state":{"enum":["active","inactive","mixed","expanded","collapsed","focused"]},
            "control":{"type":"string"},"x":{"type":"number"},"y":{"type":"number"},"to_x":{"type":"number"},"to_y":{"type":"number"},
            "key":{"type":"string"},"text":{"type":"string"},"ctrl":{"type":"boolean"},"shift":{"type":"boolean"},"alt":{"type":"boolean"},
            "steps":{"type":"integer","minimum":1,"maximum":120},"delta":{"type":"number","minimum":-4096,"maximum":4096}
        }),
        &[],
        Session::ui,
    )
}

fn page(mut rows: Vec<Json>, args: &Json) -> Json {
    let query = args["query"].as_str().unwrap_or("").trim().to_lowercase();
    if !query.is_empty() {
        rows.retain(|row| {
            let text = [
                "label", "id", "group", "category", "summary", "applet", "aliases",
            ]
            .iter()
            .filter_map(|k| row[*k].as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
            query.split_whitespace().all(|term| text.contains(term))
        });
        // Keep visual/registry order for ties and preserve the original control handles.
        rows.sort_by_cached_key(|row| {
            let label = row["label"].as_str().unwrap_or_default().to_lowercase();
            let id = row["id"].as_str().unwrap_or_default().to_lowercase();
            if label == query || id == query {
                0
            } else if row["aliases"]
                .as_str()
                .is_some_and(|words| words.split('|').any(|w| w.trim().to_lowercase() == query))
                || label.starts_with(&query)
                || id.starts_with(&query)
            {
                1
            } else {
                2
            }
        });
    }
    let offset = args["offset"].as_u64().unwrap_or(0).min(rows.len() as u64) as usize;
    let end = (offset + 40).min(rows.len());
    json!({"total":rows.len(),"items":&rows[offset..end],"next_offset":(end<rows.len()).then_some(end)})
}

/// The palette and a modal review can change independently of the canvas.
pub(super) struct DropOutcome {
    pub pending_review: bool,
    pub brush_import: Option<sue_wm::BrushImport>,
}

impl Session {
    fn last_brush_import(&self) -> Option<&sue_wm::BrushImport> {
        self.runtime.applets.get(&self.paint)?.last_brush_import()
    }

    /// MCP addresses the private window in output pixels, including on CPU.
    /// Only egui's layout and input use zoom-dependent points.
    pub(super) fn window_rect(&self) -> Rect {
        let [w, h] = self.viewport;
        Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32))
    }

    pub(super) fn drop_on_canvas(
        &mut self,
        paths: Vec<PathBuf>,
        a: &Json,
    ) -> Result<DropOutcome, String> {
        #[derive(Debug)]
        struct DropFile(PathBuf);
        impl egui::DroppedFile for DropFile {
            fn path(&self) -> &Path {
                &self.0
            }
            fn bytes(&self) -> Result<Vec<u8>, String> {
                std::fs::read(&self.0).map_err(err)
            }
        }
        self.frames(3);
        let response = self
            .ctx
            .read_response(egui::Id::unique("sue-paint-canvas"))
            .ok_or("No active canvas.")?;
        let scale = self.ctx.pixels_per_point();
        let rect = self
            .window_rect()
            .intersect(response.rect.intersect(response.interact_rect) * scale);
        let point = pos2(
            a["x"].as_f64().map_or(rect.center().x, |n| n as f32),
            a["y"].as_f64().map_or(rect.center().y, |n| n as f32),
        );
        if !rect.contains(point) || point.x >= rect.right() || point.y >= rect.bottom() {
            return Err("Drop point outside the canvas.".into());
        }
        let before = self.runtime.revision();
        let error = self.runtime.shell.last_error().0;
        self.frame(vec![Event::PointerMoved(point / scale)], false)?;
        // Only a single file can import a brush set. Snapshot after the
        // preparatory frames, immediately before delivering this drop.
        let source = match paths.as_slice() {
            [path] => path.file_name().and_then(|s| s.to_str()).map(str::to_owned),
            _ => None,
        };
        let previous = self.last_brush_import().map(|import| import.serial);
        let files = paths
            .into_iter()
            .map(|path| Arc::new(DropFile(path)) as egui::DroppedFileHandle)
            .collect();
        self.draw_frame(vec![], false, files)?;
        self.frames(6);
        let (serial, message) = self.runtime.shell.last_error();
        if error != serial {
            return Err(message.to_owned());
        }
        let brush_import = self
            .last_brush_import()
            .filter(|import| {
                Some(import.serial) != previous
                    && import.added > 0
                    && source.as_deref() == Some(import.file.as_str())
            })
            .cloned();
        // A drop is already refused if a dialog was active on entry.
        let pending_review = self.runtime.applets.captures_keys();
        if before == self.runtime.revision() && !pending_review && brush_import.is_none() {
            return Err("The drop made no edit. Check the canvas and current tool.".into());
        }
        Ok(DropOutcome {
            pending_review,
            brush_import,
        })
    }
    fn frame(&mut self, events: Vec<Event>, screen: bool) -> Result<Option<Vec<u8>>, String> {
        self.draw_frame(events, screen, vec![])
    }
    fn draw_frame(
        &mut self,
        events: Vec<Event>,
        screen: bool,
        dropped_files: Vec<egui::DroppedFileHandle>,
    ) -> Result<Option<Vec<u8>>, String> {
        self.now += Duration::from_millis(16);
        self.elapsed += 0.016;
        let bounds = self.window_rect();
        let raw = egui::RawInput {
            screen_rect: Some(bounds / self.ctx.pixels_per_point()),
            time: Some(self.elapsed),
            events,
            dropped_files,
            ..Default::default()
        };
        let output = self.ctx.run_ui(raw, |ui| {
            self.runtime.ui(ui, self.painter.upload(), self.now)
        });
        self.generation += 1;
        self.controls = output
            .platform_output
            .accesskit_update
            .iter()
            .flat_map(|u| modal::visible_nodes(&self.ctx, u))
            .filter_map(|(node, visible, focused)| {
                // AccessKit's root scales the children after layer and scroll clipping.
                let rect = bounds.intersect(visible? * output.pixels_per_point);
                let label = readable_label(node)?;
                if !rect.is_positive() {
                    return None;
                }
                Some(Control {
                    label: label.chars().take(256).collect(),
                    role: format!("{:?}", node.role()),
                    rect,
                    enabled: node.role() != egui::Role::Label && !node.is_disabled(),
                    flags: flags::Flags::read(node, focused),
                })
            })
            .collect();
        let mut rgba = None;
        if let Some(painter) = &mut self.painter.textures {
            if screen {
                let pixels = painter.paint_offscreen(
                    &self.ctx,
                    self.viewport,
                    self.runtime.theme().void,
                    output.shapes,
                    output.textures_delta,
                    output.pixels_per_point,
                )?;
                rgba = Some(pixels);
            } else {
                painter.apply_textures(output.textures_delta)
            }
        } else {
            output.drop_without_applying_deltas();
        }
        if matches!(self.runtime.pacing(self.now),sue_platform::FramePacing::WakeAt(at) if at<=self.now)
        {
            self.runtime.timer(self.painter.upload(), self.now);
        }
        Ok(rgba)
    }

    pub(super) fn screen(&mut self) -> Result<Vec<u8>, String> {
        let rgba = self.screen_rgba()?;
        sue_io::encode_png_rgba(self.viewport[0], self.viewport[1], &rgba)
    }

    pub(super) fn screen_rgba(&mut self) -> Result<Vec<u8>, String> {
        self.frames(3);
        self.frame(vec![], true)?
            .ok_or_else(|| "Window capture unavailable on CPU. Use canvas preview.".into())
    }
    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            let _ = self.frame(vec![], false);
        }
    }
    pub(super) fn catalog(&mut self, a: &Json) -> Answer {
        let kind = a["kind"].as_str().unwrap_or("commands");
        let filter = a["applet"].as_str();
        let mut rows = Vec::new();
        if kind == "commands" && self.catalog.is_empty() {
            for (m, app) in self.runtime.applets.iter() {
                let id = m.id.as_str();
                if m.id == self.paint {
                    for c in sue_paint::registry()
                        .iter()
                        .filter(|c| !c.flags.has(sue_wm::Flags::HIDDEN))
                    {
                        let mut info = json!({
                            "applet":id,"id":c.name,
                            "label":sue_paint::registry().label(c.name).unwrap_or_else(||sue_lang::text("paint",c.label)),
                            "group":c.group,"family":c.flags.has(sue_wm::Flags::FAMILY)
                        });
                        if !c.alias_key.is_empty() {
                            info["aliases"] = json!(c.aliases("paint"));
                        }
                        self.catalog.push(info);
                    }
                } else {
                    for c in app.commands() {
                        self.catalog
                            .push(json!({"applet":id,"id":c.command,"label":c.label}));
                    }
                }
            }
        }
        if kind == "commands" {
            rows.extend(
                self.catalog
                    .iter()
                    .filter(|r| filter.is_none_or(|app| r["applet"] == app))
                    .cloned(),
            );
        } else {
            for (m, app) in self.runtime.applets.iter() {
                let id = m.id.as_str();
                if filter.is_some_and(|f| id != f) {
                    continue;
                }
                if kind == "templates" {
                    let mut registered = std::collections::HashSet::new();
                    for sample in app.start_samples() {
                        if registered.insert(sample.key.to_owned()) {
                            rows.push(json!({
                                "applet":id,"id":sample.key,"label":sample.title,
                                "category":"sample","sample":true
                            }));
                        }
                    }
                    for t in app.templates() {
                        if registered.contains(t.key.as_str()) {
                            continue;
                        }
                        rows.push(
                            json!({"applet":id,"id":t.key,"label":t.label,"category":t.category}),
                        );
                    }
                } else {
                    rows.push(json!({"applet":id,"label":m.name,"summary":m.summary}));
                }
            }
        }
        Ok(page(rows, a))
    }

    pub(super) fn action(&mut self, a: &Json) -> Answer {
        let applet = AppletId::new(a["applet"].as_str().unwrap_or(sue_paint::ID)).map_err(err)?;
        let app = self
            .runtime
            .applets
            .get(&applet)
            .ok_or("Unknown applet. Search sue_catalog.")?;
        let id = a["id"].as_str().unwrap_or_default();
        let kind = a["kind"].as_str().unwrap_or("command");
        let request = match kind {
            "open" => ShellRequest::Open(applet),
            "template"
                if app.templates().iter().any(|t| t.key == id)
                    || app.start_samples().iter().any(|t| t.key == id) =>
            {
                ShellRequest::Create {
                    applet,
                    key: id.into(),
                }
            }
            "command" => {
                let found = if applet == self.paint {
                    sue_paint::registry().find(id).is_some_and(|(c, _)| {
                        !c.flags.has(sue_wm::Flags::HIDDEN)
                            && (!c.flags.has(sue_wm::Flags::FAMILY) || id.len() > c.name.len())
                    })
                } else {
                    app.commands().iter().any(|c| c.command == id)
                };
                if !found {
                    return Err(
                        "Unknown command. Use a concrete registered id from sue_catalog.".into(),
                    );
                }
                if applet == self.paint && self.runtime.shell.page() != Some(&applet) {
                    self.request(ShellRequest::Open(applet.clone()));
                    if self.runtime.shell.page() != Some(&applet) {
                        return Err("Paint could not take focus.".into());
                    }
                }
                self.runtime.follow_history();
                ShellRequest::AppletCommand {
                    applet,
                    command: id.into(),
                }
            }
            "undo" | "redo" => {
                let changed = self.context(|cx| cx.undo(kind == "redo")).map_err(err)?;
                self.frames(4);
                return Ok(json!({"history_moved":changed}));
            }
            _ => return Err("Unknown template. Use sue_catalog with kind templates.".into()),
        };
        self.request(request);
        self.catalog.clear();
        Ok(json!({"dispatched":id,"picture":self.picture().ok().map(|p|p.to_string())}))
    }

    fn controls_page(&self, a: &Json) -> Answer {
        let filter = a["state"].as_str();
        let items = self
            .controls
            .iter()
            .enumerate()
            .filter(|(_, c)| c.flags.matches(filter))
            .map(|(i, c)| {
                let r = c.rect;
                let mut row = json!({
                    "control":format!("{}-{i}", self.generation),
                    "label":c.label, "role":c.role, "enabled":c.enabled,
                    "bounds":[r.left(), r.top(), r.right(), r.bottom()]
                });
                c.flags.add_to(&mut row);
                row
            })
            .collect();
        let mut result = page(items, a);
        result["viewport"] = json!(self.viewport);
        Ok(result)
    }

    fn ui(&mut self, a: &Json) -> Answer {
        let action = a["action"].as_str().unwrap_or("list");
        let steps = a["steps"].as_u64().unwrap_or(8) as usize;
        let ctrl = a["ctrl"].as_bool().unwrap_or(false);
        let mods = Modifiers {
            ctrl,
            command: ctrl,
            shift: a["shift"].as_bool().unwrap_or(false),
            alt: a["alt"].as_bool().unwrap_or(false),
            ..Default::default()
        };
        let point = |x: &str, y: &str| -> Result<Pos2, String> {
            let p = pos2(
                a[x].as_f64().ok_or("Missing x coordinate")? as f32,
                a[y].as_f64().ok_or("Missing y coordinate")? as f32,
            );
            if p.x < 0.
                || p.y < 0.
                || p.x >= self.viewport[0] as f32
                || p.y >= self.viewport[1] as f32
            {
                return Err("Point outside window".into());
            }
            Ok(p)
        };
        match action {
            "list" => {
                self.frames(2);
                return self.controls_page(a);
            }
            "wait" => self.frames(steps),
            "leave" => {
                self.frame(vec![Event::PointerGone], false)?;
            }
            "viewport" => {
                let size = viewport(a)?;
                let mode = sue_paint::simple::MODE_KEY;
                let rice = &mut self.runtime.engine.world.rice;
                for (field, key) in [("interface", "display.interface"), ("mode", mode)] {
                    if let Some(value) = a[field].as_str() {
                        rice.set(key, sue_rice::RiceValue::Text(value.into()))
                            .map_err(err)?;
                    }
                }
                self.viewport = size;
                self.frame(vec![Event::PointerGone], false)?;
                self.frames(8);
                let rice = &self.runtime.engine.world.rice;
                return Ok(
                    json!({"viewport":size,"interface":rice.get_str("display.interface"),"mode":rice.get_str(mode)}),
                );
            }
            "text" => {
                let text = a["text"]
                    .as_str()
                    .filter(|t| t.len() <= 65536)
                    .ok_or("Supply up to 64 KiB of text")?;
                self.frame(vec![Event::Text(text.into())], false)?;
            }
            "key" => {
                let key = a["key"]
                    .as_str()
                    .and_then(egui::Key::from_name)
                    .ok_or("Unknown key")?;
                for pressed in [true, false] {
                    self.frame(
                        vec![
                            Event::ModifiersChanged(mods),
                            Event::Key {
                                key,
                                physical_key: None,
                                pressed,
                                repeat: false,
                                modifiers: mods,
                            },
                        ],
                        false,
                    )?;
                }
            }
            "click" | "hover" | "drag" | "scroll" => {
                let start = if let Some(token) = a["control"].as_str() {
                    let c = self
                        .controls
                        .iter()
                        .enumerate()
                        .find(|(i, _)| token == format!("{}-{i}", self.generation))
                        .map(|(_, c)| c)
                        .ok_or("Stale control. Search again.")?;
                    if !c.enabled && action != "hover" {
                        return Err("Control disabled".into());
                    }
                    c.rect.center()
                } else {
                    point("x", "y")?
                };
                let end = if action == "drag" {
                    point("to_x", "to_y")?
                } else {
                    start
                };
                let scale = self.ctx.pixels_per_point();
                let start = start / scale;
                let end = end / scale;
                let button = |pos, pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: mods,
                };
                // Keep modifiers down through the entire drag, including
                // PointerMoved events that have no modifier field.
                let delta = (action == "scroll")
                    .then(|| a["delta"].as_f64().ok_or("Supply scroll delta in points"))
                    .transpose()?;
                self.frame(
                    vec![Event::ModifiersChanged(mods), Event::PointerMoved(start)],
                    false,
                )?;
                if let Some(delta) = delta {
                    self.frame(
                        vec![Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            phase: egui::TouchPhase::Move,
                            source: egui::MouseWheelSource::Wheel,
                            delta: vec2(0., delta as f32 / scale),
                            modifiers: mods,
                        }],
                        false,
                    )?;
                } else if action != "hover" {
                    self.frame(vec![button(start, true)], false)?;
                    if action == "drag" {
                        for i in 1..=steps {
                            self.frame(
                                vec![Event::PointerMoved(
                                    start.lerp(end, i as f32 / steps as f32),
                                )],
                                false,
                            )?;
                        }
                    }
                    self.frame(vec![button(end, false)], false)?;
                }
            }
            _ => return Err("Unknown UI action".into()),
        }
        // Keyboard shortcuts and range selections read InputState as well
        // as the flags on each event. Release before the next MCP action.
        if mods != Modifiers::NONE
            && matches!(action, "key" | "click" | "drag" | "hover" | "scroll")
        {
            self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)], false)?;
        }
        self.frames(4);
        Ok(json!({"input":action,"picture":self.picture().ok().map(|p|p.to_string())}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_samples_are_discovered_and_open_as_editable_drawings() {
        let workspace = super::super::files::Private::new().unwrap();
        let mut session = Session::boot(&workspace.0, true).unwrap();
        let mut seen = Vec::new();
        for (key, count) in [
            ("sample.evening", 8),
            ("sample.sailing", 5),
            ("sample.evening", 8),
        ] {
            let request = json!({"kind":"templates", "query":key, "applet":sue_paint::ID});
            let page = session.execute("sue_catalog", &request).unwrap();
            let choices = page["items"].as_array().unwrap();
            assert_eq!(choices.len(), 1);
            let sample = &choices[0];
            assert_eq!(sample["sample"], true);
            assert_eq!(sample["id"], key);
            assert!(sample["label"].as_str().is_some_and(|s| !s.is_empty()));
            let open = json!({"kind":"template","applet":sample["applet"],"id":sample["id"]});
            let result = session.execute("sue_action", &open).unwrap();
            let picture = result["picture"].as_str().unwrap().to_owned();
            assert!(!seen.contains(&picture));
            seen.push(picture);
            let list = session
                .execute("sue_layer", &json!({"action":"list"}))
                .unwrap();
            assert_eq!(list["layers"].as_array().unwrap().len(), count);
        }
        let invalid = json!({"kind":"template","id":"sample.unknown"});
        assert!(session.execute("sue_action", &invalid).is_err());
    }

    #[test]
    fn static_labels_are_readable_without_exposing_input_values() {
        use egui::{Role, accesskit::Node};
        let mut label = Node::new(Role::Label);
        label.set_value("  Compare both displays  ");
        assert_eq!(readable_label(&label), Some("Compare both displays"));
        let mut entry = Node::new(Role::TextInput);
        entry.set_value("field contents");
        assert_eq!(readable_label(&entry), None);
        entry.set_label("Name");
        assert_eq!(readable_label(&entry), Some("Name"));
        let mut password = Node::new(Role::PasswordInput);
        password.set_value("private");
        assert_eq!(readable_label(&password), None);
    }

    #[test]
    fn studio_viewport_limits_keep_small_and_large_profiles_usable() {
        for [w, h] in [
            [320, 568],
            [844, 390],
            [1180, 820],
            [1440, 900],
            [2560, 1440],
        ] {
            assert_eq!(viewport(&json!({"width":w,"height":h})), Ok([w, h]));
        }
        for size in [
            json!({"width":0,"height":844}),
            json!({"width":2560,"height":2560}),
            json!({"width":1024}),
        ] {
            assert!(viewport(&size).is_err());
        }
    }

    #[test]
    fn the_last_window_pixel_is_reachable_after_resizing() {
        let root = super::super::files::Private::new().unwrap();
        let mut session = Session::boot(&root.0, true).unwrap();
        for [w, h] in [[390, 844], [1440, 900]] {
            session
                .execute("sue_ui", &json!({"action":"viewport","width":w,"height":h}))
                .unwrap();
            let scale = session.ctx.pixels_per_point();
            // Context::content_rect rounds to the layout grid. Check the
            // unrounded input extent exactly and the laid-out last pixel
            // by its center, as with a click on the edge of a preview.
            let size = session.ctx.input(|input| input.content_rect().size()) * scale;
            assert!(
                (size - vec2(w as f32, h as f32)).length() < 0.001,
                "{size:?}"
            );
            let at = pos2(w as f32 - 0.5, h as f32 - 0.5);
            assert!(session.ctx.content_rect().contains(at / scale));
            session
                .execute("sue_ui", &json!({"action":"hover","x":at.x,"y":at.y}))
                .unwrap();
            let pointer = session
                .ctx
                .input(|input| input.pointer.latest_pos())
                .unwrap();
            assert!(at.distance(pointer * scale) < 0.001);
        }
    }

    #[test]
    fn exact_controls_come_before_names_that_contain_them() {
        let rows = vec![
            json!({"label":"Pick Flying koi with the others","control":"3-0"}),
            json!({"label":"Fly up","control":"3-1"}),
            json!({"label":"Fly","control":"3-2"}),
        ];
        let found = page(rows, &json!({"query":" FLY "}));
        assert_eq!(found["items"][0]["control"], "3-2");
        assert_eq!(found["items"][1]["control"], "3-1");
        let commands = vec![json!({"label":"Create plane","group":"World Space"})];
        assert_eq!(page(commands, &json!({"query":"world plane"}))["total"], 1);
    }
}

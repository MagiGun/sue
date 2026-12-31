//! A local headless Sue session. Only sue-cli explicitly starts this
//! service. The regular app and its live documents are never attached.
mod avatar;
mod between;
mod camera2d;
mod cels;
mod document;
mod files;
mod ink;
mod layers;
mod light;
mod limb;
mod motion;
mod paths;
mod pins;
mod playback;
mod protocol;
mod rates;
mod sheet;
mod storyboard;
mod swatches;
mod text;
mod timeline_effects;
mod timing;
mod ui;
mod vector_ink;
mod world;

use super::{
    AppletId, EguiPainter, Engine, FormFactor, GpuContext, HardwareCapabilities, HeadlessHost,
    Instant, OsFamily, PlatformPaths, Runtime, ShellRequest, wgpu,
};
use serde_json::{Value as Json, json};
use std::{
    io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
};
use sue_core::EntityId;
use sue_platform::{NoTextures, TextureUpload};
use sue_wm::AppletContext;

type Answer = Result<Json, String>;
type Handler = fn(&mut Session, &Json) -> Answer;
struct Tool {
    schema: Json,
    run: Handler,
}

fn tool(name: &str, description: &str, props: Json, required: &[&str], run: Handler) -> Tool {
    Tool {
        schema: json!({"name":name,"description":description,"inputSchema":{
            "type":"object","properties":props,"required":required,"additionalProperties":false
        }}),
        run,
    }
}

// Tool contracts are static for a build. Applet commands, templates,
// controls and brush choices are still read from the running app.
static TOOLS: std::sync::LazyLock<Vec<Tool>> = std::sync::LazyLock::new(registry);

fn registry() -> Vec<Tool> {
    let mut tools = vec![
        tool(
            "sue_state",
            "Inspect current revision, applets, focused picture, native layer IDs and pending picker. Frames start at zero.",
            json!({"offset":{"type":"integer","minimum":0}}),
            &[],
            Session::state,
        ),
        tool(
            "sue_catalog",
            "Find live actions, applets or templates. Optional editable studies have sample=true and are separate from the Home canvas presets. Search by id or localized label. Use sue_action with the returned applet and id.",
            json!({
                "kind":{"enum":["commands","templates","applets"]},"query":{"type":"string"},"applet":{"type":"string"},"offset":{"type":"integer","minimum":0}
            }),
            &[],
            Session::catalog,
        ),
        tool(
            "sue_action",
            "Dispatch one registered command, open an applet or start a template in this session. Check sue_state or sue_ui for resulting controls and prompts.",
            json!({
                "kind":{"enum":["command","template","open","undo","redo"]},"applet":{"type":"string"},"id":{"type":"string"}
            }),
            &[],
            Session::action,
        ),
        document::canvas_tool(),
        camera2d::tool_spec(),
        vector_ink::tool_spec(),
        between::tool_spec(),
        between::raster_tool_spec(),
        limb::tool_spec(),
        timing::tool_spec(),
        playback::tool_spec(),
        motion::tool_spec(),
        light::tool_spec(),
        avatar::tool_spec(),
        swatches::tool_spec(),
        timeline_effects::tool_spec(),
        cels::cel_tool(),
        sheet::tool_spec(),
        storyboard::tool_spec(),
        pins::pins_tool(),
        document::preview_tool(),
        document::inspect_tool(),
        layers::layer_tool(),
        text::tool_spec(),
        paths::path_tool(),
        files::tool_spec(),
        ui::tool_spec(),
        Tool {
            schema: world::schema(),
            run: |s, a| s.on_picture(a, world::run),
        },
        Tool {
            schema: ink::schema(),
            run: |s, a| {
                if a["action"] == "list" {
                    s.context(|cx| ink::run(cx, EntityId::NIL, a))
                } else {
                    s.on_picture(a, ink::run)
                }
            },
        },
        tool(
            "sue_batch",
            "Run up to 64 ordered actions in one round trip. Standard Sue undo steps are retained. Stops at first error and reports which steps already ran. No nesting or image replies.",
            json!({
                "steps":{"type":"array","minItems":1,"maxItems":64,"items":{"type":"object","required":["tool","arguments"],"properties":{"tool":{"type":"string"},"arguments":{"type":"object"}}}}
            }),
            &["steps"],
            Session::batch,
        ),
    ];
    for entry in &mut tools {
        // Some clients require an explicit type even for a string enum.
        if let Some(properties) = entry.schema["inputSchema"]["properties"].as_object_mut() {
            for field in properties.values_mut() {
                if field["type"].is_null()
                    && field["enum"]
                        .as_array()
                        .is_some_and(|choices| choices.iter().all(Json::is_string))
                {
                    field["type"] = "string".into();
                }
            }
        }
        let revision = if entry.schema["name"] == "sue_text" {
            "Required for apply. Use the revision returned by the text preview."
        } else if entry.schema["name"] == "sue_storyboard" {
            "Required for apply. Use the revision returned by the storyboard preview."
        } else if entry.schema["name"] == "sue_raster_between" {
            "Required for apply. Use the revision returned by plan or preview."
        } else if entry.schema["name"] == "sue_sheet" {
            "Required for apply. Use the revision from the reviewed sheet."
        } else {
            "Optional. Reject stale changes after another edit."
        };
        entry.schema["inputSchema"]["properties"]["if_revision"] =
            json!({"type":"integer","minimum":0,"description":revision});
    }
    tools
}

struct Local {
    workspace: PathBuf,
    cpu: bool,
    session: Option<Session>,
}

impl protocol::Service for Local {
    fn tools(&self) -> Vec<Json> {
        TOOLS.iter().map(|t| t.schema.clone()).collect()
    }
    fn call(&mut self, name: &str, args: &Json) -> Result<Vec<Json>, String> {
        if self.session.is_none() {
            self.session = Some(Session::boot(&self.workspace, self.cpu)?);
        }
        let session = self.session.as_mut().ok_or("No active session")?;
        let mut result = session.execute(name, args)?;
        let image = result
            .as_object_mut()
            .and_then(|obj| obj.remove("image_block"));
        let mut content = vec![json!({"type":"text","text":result.to_string()})];
        if let Some(image) = image {
            content.push(image);
        }
        Ok(content)
    }
}

struct Session {
    runtime: Runtime,
    root: files::Private,
    workspace: PathBuf,
    ctx: egui::Context,
    painter: Graphics,
    now: Instant,
    elapsed: f64,
    paint: AppletId,
    viewport: [u32; 2],
    controls: Vec<ui::Control>,
    generation: u64,
    catalog: Vec<Json>,
    auto_paint_pages: Option<pins::Pages>,
    avatar_cache: Option<sue_paint::avatar::Studio>,
}

struct Graphics {
    textures: Option<EguiPainter>,
    off: NoTextures,
}

impl Graphics {
    fn upload(&mut self) -> &mut dyn TextureUpload {
        match &mut self.textures {
            Some(p) => p,
            None => &mut self.off,
        }
    }
}

impl Session {
    fn boot(workspace: &Path, cpu: bool) -> Result<Self, String> {
        use sue_platform::packages::{NoNetwork, PackageCenter};
        let root = files::Private::new()?;
        let paths = PlatformPaths {
            config_dir: root.0.join("config"),
            data_dir: root.0.join("data"),
            cache_dir: root.0.join("cache"),
            home_dir: root.0.join("home"),
        };
        std::fs::create_dir_all(&paths.home_dir).map_err(err)?;
        PackageCenter::put(Arc::new(PackageCenter::new(
            paths.packages_dir(),
            Arc::new(NoNetwork),
        )));
        let host = HeadlessHost::new(
            OsFamily::current(),
            FormFactor::Desktop,
            HardwareCapabilities::probe_portable(),
            paths,
        );
        let runtime = Runtime::new(Engine::boot(&host)?)?;
        let textures = if cpu {
            None
        } else {
            GpuContext::headless()
                .ok()
                .map(|gpu| EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb))
        };
        let mut session = Self {
            runtime,
            root,
            // Compare workspace inputs and their parent in the same path
            // representation, including the verbatim prefix on Windows.
            workspace: workspace.canonicalize().map_err(err)?,
            ctx: egui::Context::default(),
            painter: Graphics {
                textures,
                off: NoTextures,
            },
            now: Instant::now(),
            elapsed: 0.,
            paint: AppletId::new(sue_paint::ID).map_err(err)?,
            viewport: [1440, 900],
            controls: vec![],
            generation: 0,
            catalog: vec![],
            auto_paint_pages: None,
            avatar_cache: None,
        };
        session.ctx.enable_accesskit();
        session.frames(5);
        Ok(session)
    }

    fn request(&mut self, request: ShellRequest) {
        self.runtime
            .request(request, self.painter.upload(), self.now);
        self.frames(5);
    }
    fn picture(&self) -> Result<EntityId, String> {
        self.runtime
            .applets
            .get(&self.paint)
            .and_then(|p| p.focus())
            .ok_or_else(|| "Create or open a picture first.".to_string())
    }
    fn context<R>(&mut self, work: impl FnOnce(&mut AppletContext<'_>) -> R) -> R {
        self.runtime.follow_history();
        self.runtime
            .with_context(self.painter.upload(), self.now, work)
    }
    fn on_picture(
        &mut self,
        args: &Json,
        work: fn(&mut AppletContext<'_>, EntityId, &Json) -> Answer,
    ) -> Answer {
        let id = self.active_picture()?;
        self.context(|cx| work(cx, id, args))
    }

    fn active_picture(&self) -> Result<EntityId, String> {
        let id = self.picture()?;
        if self.runtime.shell.page() != Some(&self.paint) {
            return Err("Open the Paint workspace before editing.".into());
        }
        Ok(id)
    }

    fn execute(&mut self, name: &str, args: &Json) -> Answer {
        let cmd = TOOLS
            .iter()
            .find(|t| t.schema["name"] == name)
            .ok_or("Unknown Sue tool")?;
        let object = args.as_object().ok_or("Expected an object")?;
        let schema = &cmd.schema["inputSchema"];
        for (key, val) in object {
            let prop = schema["properties"]
                .get(key)
                .ok_or_else(|| format!("Unknown argument {key}"))?;
            let valid = match prop["type"].as_str() {
                Some("string") => val.is_string(),
                Some("integer") => val.is_i64() || val.is_u64(),
                Some("number") => val.is_number(),
                Some("boolean") => val.is_boolean(),
                Some("array") => val.is_array(),
                Some("object") => val.is_object(),
                _ => true,
            };
            if !valid
                || prop["enum"]
                    .as_array()
                    .is_some_and(|values| !values.contains(val))
                || val.as_f64().is_some_and(|n| {
                    prop["minimum"].as_f64().is_some_and(|m| n < m)
                        || prop["maximum"].as_f64().is_some_and(|m| n > m)
                })
            {
                return Err(format!("Invalid {key}"));
            }
        }
        if let Some(keys) = schema["required"].as_array() {
            for key in keys.iter().filter_map(Json::as_str) {
                if !object.contains_key(key) {
                    return Err(format!("Missing {key}"));
                }
            }
        }
        // An edit still worked out beside the interface lands first.
        self.runtime.finish_edits();
        let before = self.runtime.revision();
        if name == "sue_text" && args["action"] == "apply" && args["if_revision"].as_u64().is_none()
        {
            return Err("Apply requires if_revision from a current text preview.".into());
        }
        if name == "sue_storyboard"
            && args["action"] == "apply"
            && args["if_revision"].as_u64().is_none()
        {
            return Err("Apply requires if_revision from a current storyboard preview.".into());
        }
        if name == "sue_raster_between"
            && args["action"] == "apply"
            && args["if_revision"].as_u64().is_none()
        {
            return Err("Apply requires if_revision from a current raster plan or preview.".into());
        }
        if name == "sue_sheet"
            && args["action"] == "apply"
            && args["if_revision"].as_u64().is_none()
        {
            return Err("Apply requires if_revision from a current sheet review.".into());
        }
        if args["if_revision"].as_u64().is_some_and(|r| r != before) {
            return Err(format!("Stale revision. Current revision is {before}"));
        }
        if self.runtime.pending_pick().is_some()
            && !matches!(
                name,
                "sue_state" | "sue_file" | "sue_catalog" | "sue_preview" | "sue_inspect"
            )
        {
            return Err("A file picker is open. Use sue_file to answer or cancel.".into());
        }
        let data_edit = matches!(name, "sue_action" | "sue_path")
            || (name == "sue_canvas" && args["action"] != "ramp")
            || (name == "sue_avatar"
                && matches!(
                    args["action"].as_str(),
                    Some("apply" | "export" | "template")
                ))
            || (name == "sue_swatches"
                && !matches!(args["action"].as_str(), Some("list" | "inspect" | "looks")))
            || (name == "sue_light"
                && !matches!(args["action"].as_str(), Some("list" | "inspect")))
            || (name == "sue_vector" && args["action"] != "inspect")
            || (matches!(
                name,
                "sue_between"
                    | "sue_raster_between"
                    | "sue_limb"
                    | "sue_sheet"
                    | "sue_storyboard"
                    | "sue_text"
                    | "sue_timing"
                    | "sue_motion"
                    | "sue_timeline_effects"
                    | "sue_playback"
            ) && args["action"] == "apply")
            || (name == "sue_color_pins"
                && matches!(
                    args["action"].as_str(),
                    Some("apply" | "save_marks" | "clear_fills")
                ))
            || (name == "sue_camera2d"
                && !matches!(args["action"].as_str(), Some("list" | "inspect")))
            || (name == "sue_cel" && !matches!(args["action"].as_str(), Some("list" | "inspect")))
            || (name == "sue_layer"
                && !matches!(args["action"].as_str(), Some("list" | "inspect" | "at")))
            || (name == "sue_world" && !world::read_only(&args["action"]))
            || (name == "sue_ink" && args["action"] != "list")
            || (name == "sue_file"
                && matches!(
                    args["action"].as_str(),
                    Some(
                        "save"
                            | "open"
                            | "drop"
                            | "import_frames"
                            | "export_frames"
                            | "export_movie"
                            | "export_animatic"
                            | "export"
                            | "import_sheet"
                            | "export_sheet"
                    )
                ));
        if data_edit
            && (self.runtime.applets.holds_preview() || self.runtime.applets.captures_keys())
        {
            return Err("Finish the active edit or dismiss its dialog with sue_ui first.".into());
        }
        if name == "sue_canvas"
            && !matches!(args["action"].as_str(), Some("new" | "ramp"))
            && self.runtime.shell.page() != Some(&self.paint)
        {
            return Err("Open the Paint workspace before editing.".into());
        }
        // An endless canvas holds lines of its own kind. The commands know
        // what works there, these tools do not.
        let knows = match name {
            "sue_state" | "sue_catalog" | "sue_action" | "sue_batch" | "sue_ui" => true,
            "sue_canvas" => args["action"] == "new",
            "sue_file" => matches!(
                args["action"].as_str(),
                Some("list" | "open" | "save" | "answer" | "cancel")
            ),
            _ => false,
        };
        if !knows
            && self.picture().is_ok_and(|id| {
                sue_paint::endless::is_endless(&self.runtime.engine.world.arena, id)
            })
        {
            return Err("An endless canvas is in front, which only commands can edit. Open another picture first.".into());
        }
        let mut clean = args.clone();
        if let Some(obj) = clean.as_object_mut() {
            obj.remove("if_revision");
        }
        let previous_error = self.runtime.shell.last_error().0;
        if !matches!(name, "sue_avatar" | "sue_state" | "sue_batch") {
            self.avatar_cache = None;
        }
        let output = (cmd.run)(self, &clean);
        self.runtime.finish_edits();
        if before != self.runtime.revision() {
            self.auto_paint_pages = None;
            self.avatar_cache = None;
            self.controls.clear();
            self.generation += 1;
        }
        let mut result = output?;
        let (serial, message) = self.runtime.shell.last_error();
        if serial != previous_error {
            return Err(message.to_owned());
        }
        if !result.is_object() {
            result = json!({"value":result});
        }
        result["revision"] = self.runtime.revision().into();
        result["changed"] = (before != self.runtime.revision()).into();
        if let Some(pick) = self.picker() {
            result["picker"] = pick;
        }
        Ok(result)
    }
    fn batch(&mut self, args: &Json) -> Answer {
        let steps = args["steps"]
            .as_array()
            .filter(|s| (1..=64).contains(&s.len()))
            .ok_or("Supply 1 to 64 steps")?;
        let mut results = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let name = step["tool"].as_str().unwrap_or_default();
            if matches!(name, "sue_batch" | "sue_preview")
                || (matches!(
                    name,
                    "sue_between" | "sue_raster_between" | "sue_timeline_effects"
                ) && step["arguments"].get("size").is_some())
                || (matches!(name, "sue_limb" | "sue_world")
                    && step["arguments"].get("side").is_some())
                || (name == "sue_avatar"
                    && step["arguments"]["action"] == "preview"
                    && (step["arguments"]["image"] == true
                        || step["arguments"].get("edge").is_some()))
                || (name == "sue_color_pins" && step["arguments"]["image"] == true)
            {
                return Err(format!(
                    "Step {index} cannot run inside a batch. {index} completed."
                ));
            }
            match self.execute(name, &step["arguments"]) {
                Ok(result) => results.push(result),
                Err(e) => {
                    return Err(format!(
                        "Step {index} ({name}) failed. {index} completed. {e}"
                    ));
                }
            }
        }
        Ok(json!({"results":results}))
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn mcp_options(args: &[String]) -> Option<(&str, bool)> {
    match args {
        [flag, dir] if flag == "--workspace" && dir != "--cpu" => Some((dir, false)),
        [flag, dir, cpu] | [cpu, flag, dir]
            if cpu == "--cpu" && flag == "--workspace" && dir != "--cpu" =>
        {
            Some((dir, true))
        }
        _ => None,
    }
}

/// Start a local MCP subprocess. Never bind a port or attach to another app.
pub fn cli(args: &[String]) -> ExitCode {
    let Some((dir, cpu)) = mcp_options(args) else {
        eprintln!("Usage: sue-cli mcp --workspace <folder> [--cpu]");
        return ExitCode::FAILURE;
    };
    if !Path::new(dir).is_dir() {
        eprintln!("Choose an existing folder with --workspace.");
        return ExitCode::FAILURE;
    }
    let workspace = match std::fs::canonicalize(dir) {
        Ok(path) => path,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    sue_platform::isolate_agent_session();
    let mut server = Local {
        workspace,
        cpu,
        session: None,
    };
    let served = protocol::serve(io::stdin().lock(), io::stdout().lock(), &mut server);
    sue_paint::movie::close();
    if let Err(e) = served {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[test]
fn mcp_cli_requires_one_workspace_and_accepts_either_cpu_flag_order() {
    for args in [
        ["--cpu", "--workspace", "paint me"],
        ["--workspace", "paint me", "--cpu"],
    ] {
        assert_eq!(
            mcp_options(&args.map(String::from)),
            Some(("paint me", true))
        );
    }
    assert_eq!(
        mcp_options(&["--workspace", "ink"].map(String::from)),
        Some(("ink", false))
    );
    assert!(mcp_options(&["--workspace", "--cpu"].map(String::from)).is_none());
    assert!(mcp_options(&["--cpu", "--workspace", "ink", "--cpu"].map(String::from)).is_none());
    assert!(mcp_options(&["--workspace", "ink", "--other"].map(String::from)).is_none());
    assert!(mcp_options(&["--other", "ink"].map(String::from)).is_none());
}

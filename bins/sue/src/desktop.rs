//! The live GPU window: the runtime driven by the native desktop host.

use sue_platform::time::Instant;
use sue_platform::{
    DesktopApp, DesktopHost, DesktopOptions, FramePacing, GpuPreference, PlatformHost,
    PlatformPaths, WindowSpec, audio_output_devices, run_desktop, write_atomic,
};
use sue_rice::{DEFAULT_RICE, RiceSchema};
use sue_wm::brand::AppIcon;

use crate::engine::{BootOptions, Engine, RICE_FILE};
use crate::runtime::Runtime;

/// The window title (house style: exactly `Sue`).
pub const TITLE: &str = "Sue";

/// Seed the context before egui-winit converts the first window and pointer
/// coordinates. Later changes use the shell's deferred zoom after a gesture.
fn initial_scale(ctx: &egui::Context, config: &sue_wm::WmConfig) {
    ctx.options_mut(|options| options.zoom_factor = config.ui_scale.factor());
}

#[derive(Default)]
struct DesktopShell {
    runtime: Option<Runtime>,
    icon: Option<AppIcon>,
}

impl DesktopShell {
    // The setting is a borrowed lookup. Decode pixels only when the
    // choice changes, a window opens, or the OS asks for a new scale.
    fn sync_icon(&mut self, host: &mut DesktopHost) {
        if let Some(runtime) = &self.runtime {
            let icon = AppIcon::from_rice(&runtime.engine.world.rice);
            if self.icon != Some(icon) {
                host.set_window_icons(move |side| icon.pixels(side));
                sue_platform::set_tab_icon(icon.id(), icon.svg(32));
                self.icon = Some(icon);
            }
        }
    }
}

impl DesktopApp for DesktopShell {
    fn start(&mut self, host: &mut DesktopHost) -> Result<(), String> {
        let rice_path = host.paths().rice_dir().join(RICE_FILE);
        if !sue_platform::fs::exists(&rice_path) {
            // Seed the live rice file with the shipped defaults, byte for byte.
            write_atomic(&rice_path, DEFAULT_RICE.as_bytes())
                .map_err(|error| format!("cannot create {}: {error}", rice_path.display()))?;
        }
        let options = BootOptions {
            audio_devices: audio_output_devices(),
            gpu_label: Some(host.gpu().adapter_label()),
            gpu_kind: Some(host.gpu().adapter_kind().to_owned()),
            gpus: host.gpu().available().to_vec(),
        };
        // Sue starts in the system's language when it has it.
        sue_lang::set_system(&sue_platform::system_languages());
        let engine = Engine::boot_with(&*host, options)?;
        initial_scale(host.egui(), &engine.config);
        sue_lang::set_language(&engine.config.language);
        let mut runtime = Runtime::new(engine)?.interactive(true);
        runtime.shell.set_own_frame(sue_platform::own_frames());
        // Views go to windows of their own where the system has them.
        runtime.shell.set_window_support(host.window_support());
        host.set_clear_color(runtime.theme().void);
        self.runtime = Some(runtime);
        self.sync_icon(host);
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui, host: &mut DesktopHost) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        runtime.ui(ui, host.textures(), Instant::now());
        host.set_clear_color(runtime.theme().void);
        if runtime.wants_exit() {
            host.request_exit();
        }
        self.sync_icon(host);
    }

    fn timer(&mut self, host: &mut DesktopHost) -> bool {
        let redraw = self
            .runtime
            .as_mut()
            .is_some_and(|runtime| runtime.timer(host.textures(), Instant::now()));
        self.sync_icon(host);
        redraw
    }

    fn pacing(&mut self, now: Instant) -> FramePacing {
        self.runtime
            .as_ref()
            .map_or(FramePacing::Sleep, |runtime| runtime.pacing(now))
    }

    fn close_requested(&mut self, _host: &mut DesktopHost) -> bool {
        self.runtime.as_mut().is_none_or(Runtime::close_requested)
    }

    fn suspend(&mut self) {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.suspend();
        }
    }

    fn windows(&mut self) -> Vec<WindowSpec> {
        self.runtime
            .as_ref()
            .map_or_else(Vec::new, Runtime::windows)
    }

    fn window_ui(&mut self, key: &str, ui: &mut egui::Ui, host: &mut DesktopHost) {
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        runtime.window_ui(key, ui, host.textures(), Instant::now());
        if runtime.wants_exit() {
            host.request_exit();
        }
        self.sync_icon(host);
    }

    fn window_close_requested(&mut self, key: &str, host: &mut DesktopHost) {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.window_closed(key, host.textures(), Instant::now());
        }
    }

    fn revision(&self) -> u64 {
        self.runtime.as_ref().map_or(0, Runtime::revision)
    }

    fn exit(&mut self, _host: &mut DesktopHost) {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.shutdown();
            if runtime.wants_restart()
                && let Ok(exe) = std::env::current_exe()
            {
                // A fresh Sue picks up what only applies at startup (the GPU).
                let _ = std::process::Command::new(exe)
                    .args(std::env::args_os().skip(1))
                    .spawn();
            }
        }
    }
}

/// Opens the window and runs until it closes.
///
/// # Errors
/// Window, GPU or boot failures.
pub fn run() -> Result<(), String> {
    sue_core::seed_entity_ids(sue_platform::random_seed());
    // An isolated Windows profile can preview both touch layouts
    // without changing monitor or system DPI settings.
    let (width, height) = match std::env::var("SUE_MOBILE_PREVIEW").as_deref() {
        Ok("phone") => (390., 744.),
        Ok("tablet") => (1180., 820.),
        _ => (1440., 900.),
    };
    let (gpu, icon) = startup_preferences();
    run_desktop(
        DesktopShell::default(),
        DesktopOptions {
            title: TITLE.to_owned(),
            width,
            height,
            gpu,
            icon: icon.pixels(256),
            app_id: sue_wm::brand::APP_ID.to_owned(),
            decorations: !sue_platform::own_frames(),
        },
    )
    .map_err(|error| error.to_string())
}

/// The same GPU preference used by the live window, for snapshot comparisons.
pub(crate) fn gpu_preference() -> GpuPreference {
    startup_preferences().0
}

/// A window can be visible before the engine boots. Read the initial
/// icon and GPU choice together, falling back to their shipped defaults.
fn startup_preferences() -> (GpuPreference, AppIcon) {
    PlatformPaths::detect()
        .ok()
        .and_then(|paths| sue_platform::fs::read_to_string(paths.rice_dir().join(RICE_FILE)).ok())
        .and_then(|text| RiceSchema::parse(&text).ok())
        .map(|rice| {
            let gpu = rice
                .get_str("display.gpu_preference")
                .map(GpuPreference::from_setting)
                .unwrap_or_default();
            (gpu, AppIcon::from_rice(&rice))
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_uses_the_saved_scale_and_device_density_once() {
        for (saved, expected, native) in [
            ("auto", 0.9, 1.),
            ("100", 0.9, 1.25),
            ("90", 0.81, 2.),
            ("75", 0.675, 3.),
            ("200", 1.8, 1.5),
        ] {
            let mut rice = RiceSchema::parse(&format!(
                "[display]\nui_scale = \"{saved}\" # {{auto|75|90|100|200}}\n"
            ))
            .unwrap();
            sue_wm::register_rice(&mut rice).unwrap();
            let config = sue_wm::WmConfig::from_rice(&rice).unwrap();
            let ctx = egui::Context::default();
            initial_scale(&ctx, &config);
            // The host reads zoom before it hands egui the very first input.
            assert_eq!(ctx.zoom_factor(), expected);
            let pixels = egui::vec2(1170., 2532.);
            let size = pixels / (native * ctx.zoom_factor());
            let mut raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                ..Default::default()
            };
            raw.viewports
                .entry(raw.viewport_id)
                .or_default()
                .native_pixels_per_point = Some(native);
            ctx.run_ui(raw, |ui| {
                let ppp = ui.ctx().pixels_per_point();
                assert_eq!(ppp, native * expected);
                let content = ui.ctx().input(|input| input.content_rect());
                assert!((content.size() * ppp - pixels).length() < 0.001);
            })
            .drop_without_applying_deltas();
        }
    }
}

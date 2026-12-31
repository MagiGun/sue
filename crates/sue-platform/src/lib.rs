//! # sue-platform: desktop and mobile OS abstraction
//!
//! The **only** crate allowed to contain OS-specific code (backbone rule 6). Everything
//! above it talks to the [`PlatformHost`] trait and the portable types here:
//! [`OsFamily`], [`FormFactor`], [`HardwareCapabilities`], [`PlatformPaths`]
//! and the unified [`InputEvent`].
//!
//! Two hosts implement the trait. [`HeadlessHost`] has virtual surfaces and an
//! injectable input queue, for CI, the self-check and remote scripting.
//! [`DesktopHost`] opens a native `winit` window with a `wgpu` surface and
//! egui on top (`egui-winit` input and clipboard, [`EguiPainter`] drawing),
//! driven by [`run_desktop`], which sleeps at 0 FPS whenever neither the
//! application nor egui wants a frame. The `wgpu` surface is created through
//! its safe API, so this crate keeps `unsafe` forbidden like every other one.
//!
//! The rest of the OS surface lives here too: [`AudioOutput`] (a `cpal`
//! stream fed by a lock-free ring), [`list_dir`] and [`write_atomic`], the
//! system's languages ([`system_languages`]), and
//! hand-offs to the system browser, file manager and the system's own file
//! dialogs (on phones and tablets they answer later, see [`poll_picks`]),
//! and Sue's own updates ([`update`]).
//!
//! Specification: `HUMANZ.md` §3.1, §3.2 and §3.5.

#[cfg(target_os = "android")]
pub mod android;
mod audio;
pub mod camera;
#[cfg(not(target_arch = "wasm32"))]
pub mod companion;
#[cfg(target_arch = "wasm32")]
#[path = "web/companion.rs"]
pub mod companion;
mod desktop;
mod device;
#[path = "web/favicon.rs"]
mod favicon;
pub mod fs;
mod gpu;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu_bench;
mod gpu_canvas;
mod host;
#[cfg(target_os = "windows")]
mod ink_pen;
mod input;
#[cfg(target_os = "ios")]
mod ios;
mod locale;
pub mod movie;
mod os;
pub mod packages;
mod paint;
mod paths;
#[cfg_attr(
    not(any(target_os = "android", target_os = "ios")),
    allow(
        dead_code,
        reason = "only phones and tablets stage picked files; the tests run it everywhere"
    )
)]
mod picks;
pub mod scan;
pub mod screen;
pub mod stylus;
#[cfg_attr(
    not(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    )),
    allow(
        dead_code,
        reason = "only Linux and the BSDs read pen tablets through X11; the tests run it everywhere"
    )
)]
mod tablets;
mod threads;
pub mod time;
pub mod update;
#[cfg_attr(
    not(target_arch = "wasm32"),
    allow(
        dead_code,
        reason = "only the browser keeps its files in memory; the tests run it everywhere"
    )
)]
mod vfs;
pub mod video;
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
mod viewports;
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
mod wayland_pen;
#[cfg(target_arch = "wasm32")]
pub mod web;
pub mod windows;
#[cfg(target_os = "windows")]
mod wintab_pen;
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly"
))]
mod xinput_pen;

pub use audio::{
    AudioConfig, AudioInput, AudioOutput, AudioSink, AudioStreamInfo, NullAudio, RealtimeStatus,
    audio_output_devices,
};
pub use desktop::{
    DesktopApp, DesktopHost, DesktopOptions, FramePacing, MAIN_SURFACE, run_desktop,
};
pub use device::{
    FormFactor, GpuTier, GpuVendor, GraphicsApi, HardwareCapabilities, OsFamily, PowerSource,
    undo_memory,
};
pub use favicon::set_tab_icon;
pub use fs::{DirEntryInfo, hidden_by_os, list_dir, write_atomic, write_atomic_with};
pub use gpu::{GpuContext, GpuPreference, WindowSurface, describe_adapter, device_kind};
pub use gpu_canvas::{
    CanvasGpu, CanvasGpuError, FILTER_PARAMS, FILTER_PRELUDE, FilterJob, GpuCanvas, MESH_PARAMS,
    MESH_PRELUDE, MeshJob, PAGE, PRELUDE, Page, PageKind, Tile,
};
pub use host::{
    HeadlessHost, PlatformError, PlatformHost, SafeAreaInsets, SurfaceDescriptor, SurfaceId,
    SurfaceInfo,
};
pub use input::{
    FileDrop, InputEvent, Key, KeyEvent, Modifiers, MouseButton, MouseEvent, NamedKey, Point,
    ScreenEdge, StylusSample, SwipeDirection, TouchGesture, WindowEvent,
};
pub use locale::{normalize_language, system_languages};
pub use os::{
    FileFilter, HAS_IMAGE_CLIPBOARD, PickNews, Picking, ShownPlace, computer_name, copy_image,
    copy_text, deliver_picked_files, file_manager, open_document, open_url, paste_image,
    paste_text, pick_folder, pick_open_file, pick_open_files, pick_save_file, picks_busy,
    poll_picks, reveal_file, reveal_folder, shown_path, shown_place, stays_in_cache, user_name,
    web_url,
};
pub use paint::{EguiPainter, FinerPart, FinerView, NoTextures, TextureUpload};
pub use paths::{PlatformPaths, font_dirs, system_font_dirs};
pub use threads::serve_interface_first;
pub use windows::{HeadlessWindows, Screen, WindowSet, WindowSpec, WindowSupport};

static AGENT_SESSION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Call once at startup in a dedicated headless agent process, before
/// creating the engine or any workers. This permanently disables system
/// clipboard access, cameras, screen sampling, native pickers and opening
/// documents, folders and links through Sue's platform helpers.
///
/// The caller still controls file access, profile paths and networking.
pub fn isolate_agent_session() {
    AGENT_SESSION.store(true, std::sync::atomic::Ordering::Release);
}

/// Whether this process has opted into [`isolate_agent_session`].
#[must_use]
pub fn is_agent_session() -> bool {
    AGENT_SESSION.load(std::sync::atomic::Ordering::Acquire)
}

/// Random bits for seeding entity ids (`sue_core::seed_entity_ids`): the
/// page's own randomness in the browser, where std has none; elsewhere
/// std's hasher keys, which the system fills.
#[must_use]
pub fn random_seed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        web::random_seed()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::hash::{BuildHasher, Hasher};
        let mut hasher = std::hash::RandomState::new().build_hasher();
        hasher.write_u32(std::process::id());
        hasher.finish()
    }
}

/// `true` where Sue draws its windows' frames itself (the title bar with
/// the title in the middle, its buttons, and the edges to resize), as Clip
/// Studio Paint does: Windows, Linux and the BSDs. macOS keeps its own
/// frame and its colored buttons; phones and the browser have none.
#[must_use]
pub fn own_frames() -> bool {
    cfg!(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))
}

/// `true` where text files end their lines with CRLF by custom (Windows),
/// so an export's line endings can follow the system by default.
#[must_use]
pub const fn crlf_line_ends() -> bool {
    cfg!(target_os = "windows")
}

/// This run's process id; in the browser, which has none, a number
/// drawn once per page so two tabs still tell their work apart.
#[must_use]
pub fn process_id() -> u32 {
    #[cfg(target_arch = "wasm32")]
    {
        static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        *ID.get_or_init(|| (web::random_seed() >> 32) as u32)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::process::id()
    }
}

/// The `wgpu` version Sue renders with, re-exported so renderers match it.
pub use wgpu;

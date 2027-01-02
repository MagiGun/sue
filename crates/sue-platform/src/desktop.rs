//! The native desktop host: a main `winit` window, a `wgpu` surface, and
//! egui (`egui-winit` for input, IME and the clipboard; [`EguiPainter`] for
//! drawing).
//!
//! On a desktop the application can have more windows besides the main
//! one ([`DesktopApp::windows`], see [`crate::windows`]): each is a
//! system window with Sue's frame that can go to another screen, with its
//! own surface, input, scale factor and frames. A window draws for its own
//! input, for its own motion, and when what it shows changed in another
//! window ([`DesktopApp::revision`]), never because another window drew.
//! Where the system has one window (phones, tablets, the browser) the
//! application draws them inside the main window instead.
//!
//! Rendering is event-driven. After every frame the loop asks two
//! questions: does the application still animate (a stroke, a progress
//! bar), and when does egui want its next frame (a caret blink)? With neither, it blocks in
//! [`ControlFlow::Wait`] and draws nothing until input arrives.
//!
//! In the browser the window is the page's canvas and the loop is the
//! browser's own: the GPU and the page's saved files arrive later
//! (nothing may block there), so the host is made once they come.

use std::sync::Arc;
use std::time::Duration;

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{StartCause, WindowEvent as OsWindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Icon, Window, WindowId};

use crate::gpu::{GpuContext, GpuPreference, WindowSurface};
use crate::paint::EguiPainter;
use crate::time::Instant;
use crate::windows::{WindowSpec, WindowSupport};
use crate::{
    FormFactor, HardwareCapabilities, InputEvent, OsFamily, PlatformError, PlatformHost,
    PlatformPaths, SafeAreaInsets, SurfaceDescriptor, SurfaceId, SurfaceInfo,
};

#[cfg(any(target_os = "android", test))]
mod android_input;
#[cfg(any(target_arch = "wasm32", test))]
mod page_size;
#[cfg(any(target_os = "windows", target_arch = "wasm32", test))]
mod pen_contacts;
#[cfg(target_os = "windows")]
mod windows_drop;

fn main_pixels(
    window: &Window,
    measured: winit::dpi::PhysicalSize<u32>,
    _gpu: &GpuContext,
) -> (winit::dpi::PhysicalSize<u32>, f32) {
    let scale = window.scale_factor() as f32;
    #[cfg(target_arch = "wasm32")]
    {
        page_size::resolve(
            measured,
            crate::web::page::canvas_size(),
            scale,
            _gpu.device.limits().max_texture_dimension_2d,
        )
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        (measured, scale)
    }
}

/// What the application wants from the loop after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FramePacing {
    /// Nothing moves: draw nothing until input arrives (0 FPS).
    Sleep,
    /// Nothing moves, but timed work is due at this instant (an audio queue
    /// to top up, a message to clear, an autosave).
    WakeAt(Instant),
    /// Something moves: keep drawing at up to `target_hz`.
    Animate {
        /// Frame rate cap from the hardware profile.
        target_hz: u32,
    },
}

/// Window options.
#[derive(Clone, Debug, PartialEq)]
pub struct DesktopOptions {
    /// Window title.
    pub title: String,
    /// Initial width in logical pixels.
    pub width: f32,
    /// Initial height in logical pixels.
    pub height: f32,
    /// Which GPU draws the window (from rice).
    pub gpu: GpuPreference,
    /// Initial square RGBA8 pixels and their side. Windows prefers the
    /// first icon resource unless the app calls [`DesktopHost::set_window_icons`].
    pub icon: Option<(Vec<u8>, u32)>,
    /// The application's id in reverse domain form, such as
    /// `io.github.MagiGun.Sue`. Linux and BSD desktops (Wayland's app id,
    /// X11's `WM_CLASS`) match it to the `.desktop` file of the same name,
    /// which names the icon the window, the taskbar and the switcher show.
    /// Empty leaves it to the system.
    pub app_id: String,
    /// The system draws the window's frame; when `false` Sue draws its own
    /// (see [`crate::own_frames`]).
    pub decorations: bool,
}

/// The icon from the pixels the options give.
fn pixel_icon(options: &DesktopOptions) -> Option<Icon> {
    options
        .icon
        .as_ref()
        .and_then(|(rgba, side)| Icon::from_rgba(rgba.clone(), *side, *side).ok())
}

/// Windows shows two icons: the window icon (the small one, in the title
/// bar) and the taskbar icon (the big one, in the taskbar and Alt+Tab).
/// The window starts hidden and appears once Sue has started and drawn
/// its first frame: the taskbar asks the window for its icon when it
/// appears, gives up on a window too busy to answer (starting the GPU and
/// the engine) and does not ask again, leaving a generic icon.
#[cfg(target_os = "windows")]
fn system_attributes(
    attributes: winit::window::WindowAttributes,
    options: &DesktopOptions,
) -> winit::window::WindowAttributes {
    use winit::platform::windows::WindowAttributesExtWindows;
    attributes
        // Sue registers its own OLE target after window creation.
        .with_drag_and_drop(false)
        .with_taskbar_icon(pixel_icon(options))
        .with_visible(false)
}

/// Wayland and X11 desktops find the window's icon through its app id.
#[cfg(any(
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd"
))]
fn system_attributes(
    attributes: winit::window::WindowAttributes,
    options: &DesktopOptions,
) -> winit::window::WindowAttributes {
    use winit::platform::wayland::WindowAttributesExtWayland;
    if options.app_id.is_empty() {
        attributes
    } else {
        // One name serves both: Wayland's app id and X11's WM_CLASS.
        attributes.with_name(options.app_id.clone(), options.app_id.clone())
    }
}

/// The browser draws Sue on the page's `<canvas id="sue">`, which the
/// page sizes, or on a canvas of its own added to the page.
#[cfg(target_arch = "wasm32")]
fn web_attributes(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use wasm_bindgen::JsCast;
    use winit::platform::web::WindowAttributesExtWebSys;
    let canvas = web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.get_element_by_id("sue"))
        .and_then(|element| element.dyn_into::<web_sys::HtmlCanvasElement>().ok());
    attributes
        .with_append(canvas.is_none())
        .with_canvas(canvas)
        .with_prevent_default(true)
        .with_focusable(true)
}

/// Elsewhere the system takes the icon from the app bundle or package.
#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd"
)))]
fn system_attributes(
    attributes: winit::window::WindowAttributes,
    _options: &DesktopOptions,
) -> winit::window::WindowAttributes {
    attributes
}

#[cfg(target_os = "windows")]
type IconSource = dyn Fn(u32) -> Option<(Vec<u8>, u32)>;

/// The title bar shows 16 points and the taskbar 24. Windows asks for its
/// larger icon and shrinks what it gets, so an icon of the exact size stays
/// sharp there.
#[cfg(any(target_os = "windows", test))]
fn icon_sizes(scale: f64) -> [u32; 2] {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.
    };
    [16., 24.].map(|points| (points * scale).round().clamp(16., 256.) as u32)
}

/// Ask for each optical size separately. Fall back to the corresponding
/// frame of the executable icon if the app cannot supply one.
#[cfg(target_os = "windows")]
fn windows_icons(window: &Window, scale: f64, source: Option<&IconSource>) {
    use winit::dpi::PhysicalSize;
    use winit::platform::windows::{IconExtWindows, WindowExtWindows};
    let icon = |side| {
        source
            .and_then(|pixels| pixels(side))
            .and_then(|(rgba, size)| Icon::from_rgba(rgba, size, size).ok())
            .or_else(|| Icon::from_resource(1, Some(PhysicalSize::new(side, side))).ok())
    };
    let [small, big] = icon_sizes(scale);
    if let Some(small) = icon(small) {
        window.set_window_icon(Some(small));
    }
    if let Some(big) = icon(big) {
        window.set_taskbar_icon(Some(big));
    }
}

/// An application driven by the desktop host.
pub trait DesktopApp {
    /// Called once the window and GPU exist.
    ///
    /// # Errors
    /// A message explaining why the application cannot start.
    fn start(&mut self, host: &mut DesktopHost) -> Result<(), String>;

    /// Builds one frame of the interface into the root `ui`, which covers
    /// the window.
    fn ui(&mut self, ui: &mut egui::Ui, host: &mut DesktopHost);

    /// Runs timed work that [`FramePacing::WakeAt`] asked for. Returns `true`
    /// if the window must be redrawn.
    fn timer(&mut self, host: &mut DesktopHost) -> bool {
        let _ = host;
        false
    }

    /// What the loop should do next.
    fn pacing(&mut self, now: Instant) -> FramePacing;

    /// The user asked to close the window. Return `true` to close now, or
    /// `false` to keep running (for example to ask first, then call
    /// [`DesktopHost::request_exit`]).
    fn close_requested(&mut self, host: &mut DesktopHost) -> bool {
        let _ = host;
        true
    }

    /// Android is taking the window away. Queue any recovery work now,
    /// without waiting on document providers or another frame.
    fn suspend(&mut self) {}

    /// The loop is about to end: save what must survive.
    fn exit(&mut self, host: &mut DesktopHost) {
        let _ = host;
    }

    /// The windows it wants besides the main one, asked after every event.
    /// A key that leaves the list closes its window; a new key opens one.
    /// Only hosts with [`WindowSupport::Many`] open them.
    fn windows(&mut self) -> Vec<WindowSpec> {
        Vec::new()
    }

    /// Builds one frame of the window named `key` into `ui`, which covers
    /// it. Runs in that window's own frames, apart from the main window's.
    fn window_ui(&mut self, key: &str, ui: &mut egui::Ui, host: &mut DesktopHost) {
        let _ = (key, ui, host);
    }

    /// The person closed the window named `key` (its close button, or the
    /// system closed it, or it could not be opened). It closes once
    /// [`Self::windows`] leaves it out.
    fn window_close_requested(&mut self, key: &str, host: &mut DesktopHost) {
        let _ = (key, host);
    }

    /// A number that changes whenever what any window shows may have
    /// changed (a document, the settings). A window whose last frame showed
    /// another number draws again.
    fn revision(&self) -> u64 {
        0
    }
}

/// One of the application's windows besides the main one.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
struct OsWindow {
    #[cfg(target_os = "windows")]
    drops: Option<windows_drop::Drops>,
    window: Arc<Window>,
    /// `None` when the GPU could not draw into it.
    surface: Option<WindowSurface>,
    state: egui_winit::State,
}

/// The id of the main window surface.
pub const MAIN_SURFACE: SurfaceId = SurfaceId(0);

struct OpenedWindow {
    #[cfg(target_os = "windows")]
    drops: Option<windows_drop::Drops>,
    window: Arc<Window>,
}

fn create_window(
    event_loop: &ActiveEventLoop,
    attributes: winit::window::WindowAttributes,
) -> Result<OpenedWindow, PlatformError> {
    let window = event_loop
        .create_window(attributes)
        .map(Arc::new)
        .map_err(|error| PlatformError::Window(error.to_string()))?;
    Ok(OpenedWindow {
        // Winit panics on an incompatible COM apartment. If registration
        // fails, keep this window usable with the ordinary Open command.
        #[cfg(target_os = "windows")]
        drops: windows_drop::Drops::install(&window),
        window,
    })
}

/// Winit already divided the window and touch positions by the UI zoom.
/// The system bars and keyboard still use the device's logical pixels.
#[cfg(any(target_os = "android", target_os = "ios", target_arch = "wasm32", test))]
fn mobile_rect(screen: egui::Rect, bars: SafeAreaInsets, keyboard: f32, zoom: f32) -> egui::Rect {
    let min = (screen.min + egui::vec2(bars.left, bars.top) / zoom).min(screen.max);
    // The keyboard also covers the home indicator.
    let max = screen.max - egui::vec2(bars.right, bars.bottom.max(keyboard)) / zoom;
    egui::Rect::from_min_max(min, max.max(min))
}

/// The live window with its GPU surface and egui state.
pub struct DesktopHost {
    #[cfg(target_os = "windows")]
    drops: Option<windows_drop::Drops>,
    #[cfg(target_os = "windows")]
    icon_source: Option<Box<IconSource>>,
    window: Arc<Window>,
    gpu: GpuContext,
    /// `None` while the system has taken the window away.
    surface: Option<WindowSurface>,
    painter: EguiPainter,
    egui: egui_winit::State,
    ctx: egui::Context,
    os: OsFamily,
    form_factor: FormFactor,
    capabilities: HardwareCapabilities,
    paths: PlatformPaths,
    info: SurfaceInfo,
    /// UIKit sends the safe area on window changes, independently of UI zoom.
    #[cfg(target_os = "ios")]
    ios_bars: SafeAreaInsets,
    clear: egui::Color32,
    repaint_at: Option<Instant>,
    exit_requested: bool,
    /// Shift, Ctrl, Alt and the logo key as the last ModifiersChanged
    /// event left them.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    modifiers_held: winit::keyboard::ModifiersState,
    /// Dialogs and floating palettes in windows of their own.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    viewports: crate::viewports::Shared,
    /// The application's windows besides the main one.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    windows: crate::windows::WindowSet<OsWindow>,
    /// Windows whose closing the application has to hear of, by key.
    close_asked: Vec<String>,
    /// How the main window was asked for: other windows open the same way.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    options: DesktopOptions,
    /// The display and the GPU asked for, to open a GPU again after the
    /// device was lost.
    display: winit::event_loop::OwnedDisplayHandle,
    preference: GpuPreference,
    /// In the browser, a GPU being opened again after the device was lost:
    /// filled when it opened (or failed), on the page's own time.
    #[cfg(target_arch = "wasm32")]
    renewing: Option<std::rc::Rc<std::cell::RefCell<Option<Opened>>>>,
    /// Joins the window's pointer and touch events with the pens' packets
    /// for the pen's sample stream (see `crate::stylus`).
    pen: crate::stylus::Router,
    #[cfg(target_os = "android")]
    android_contacts: android_input::Contacts,
    #[cfg(any(target_os = "windows", target_arch = "wasm32"))]
    pen_contacts: pen_contacts::Contacts,
    /// A Windows Ink pen's packets, each with its own pressure.
    #[cfg(target_os = "windows")]
    ink: crate::ink_pen::InkHistory,
    /// A WinTab tablet's pen (see `crate::wintab_pen`): `None` until the
    /// first frame looks for one, then whether there is one.
    #[cfg(target_os = "windows")]
    tablet: Option<Option<crate::wintab_pen::Tablet>>,
    /// A pen tablet's pressure, tilt and eraser through XInput2 (see
    /// `crate::xinput_pen`): `None` until the first frame looks, then the
    /// connection, while the window is an X11 one and the server answers.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    xinput: Option<Option<crate::xinput_pen::Tablet>>,
    /// A pen under Wayland, through tablet-v2 on winit's own connection
    /// (see `crate::wayland_pen`): `None` until the first frame looks,
    /// then the tablet while the window is a Wayland one. It must go
    /// before winit's event loop does (`Runner::exiting`).
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    wayland_pen: Option<Option<crate::wayland_pen::Tablet>>,
}

impl std::fmt::Debug for DesktopHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopHost")
            .field("gpu", &self.gpu)
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl DesktopHost {
    /// What Android's system bars and on-screen keyboard cover of the
    /// window, in logical pixels. `None` until Android has said.
    #[cfg(target_os = "android")]
    fn android_insets(&self) -> Option<SafeAreaInsets> {
        let app = crate::android::app()?;
        let content = app.content_rect();
        let size = self.window.inner_size();
        let scale = self.window.scale_factor() as f32;
        if content.right <= content.left || content.bottom <= content.top {
            return None;
        }
        Some(SafeAreaInsets {
            top: content.top.max(0) as f32 / scale,
            left: content.left.max(0) as f32 / scale,
            right: (size.width as i32 - content.right).max(0) as f32 / scale,
            bottom: (size.height as i32 - content.bottom).max(0) as f32 / scale,
        })
    }

    /// `true` when Android moved the content rectangle since the last
    /// frame: the on-screen keyboard came up or went away (the activity
    /// resizes for it), which reaches winit with no event of its own.
    #[cfg(target_os = "android")]
    fn android_content_moved(&self) -> bool {
        self.android_insets()
            .is_some_and(|insets| insets != self.info.safe_area)
    }

    /// `true` when iOS's on-screen keyboard moved since the last frame: it
    /// came up, went away or changed height, which reaches winit with no
    /// event of its own.
    #[cfg(target_os = "ios")]
    fn ios_keyboard_moved(&self) -> bool {
        (sue_ios::keyboard_inset() - self.info.safe_area.bottom).abs() > 0.5
    }

    /// `true` when the GPU can draw: after the device was lost (a driver
    /// reset, an unplugged GPU, a phone's or browser's GPU process gone) a
    /// GPU is opened again and the painter and every window's surface are
    /// made anew on it; egui's textures go up again from the painter's
    /// copies, the pictures as they are asked for. `false` while no GPU
    /// opens: nothing is drawn, and it is tried again in a second. The
    /// browser may not wait, so there it opens on the page's time and is
    /// taken up by the next frame.
    fn gpu_ready(&mut self) -> bool {
        if !self.painter.is_lost() {
            return true;
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let opened = pollster::block_on(open_gpu(
                Arc::clone(&self.window),
                self.display.clone(),
                self.preference,
            ));
            if let Ok((gpu, surface)) = opened
                && self.adopt_gpu(gpu, surface)
            {
                eprintln!("sue: the graphics device was lost; drawing on a new one");
                return true;
            }
        }
        #[cfg(target_arch = "wasm32")]
        if self.renew_in_browser() {
            web_sys::console::warn_1(
                &"sue: the graphics device was lost; drawing on a new one".into(),
            );
            return true;
        }
        self.repaint_at = Some(Instant::now() + Duration::from_secs(1));
        false
    }

    /// Takes up the GPU opened again in the browser when it is there, or
    /// starts opening it; `true` once it draws.
    #[cfg(target_arch = "wasm32")]
    fn renew_in_browser(&mut self) -> bool {
        if let Some(slot) = &self.renewing {
            let Some(opened) = slot.borrow_mut().take() else {
                return false;
            };
            self.renewing = None;
            return opened.is_ok_and(|(gpu, surface)| self.adopt_gpu(gpu, surface));
        }
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        self.renewing = Some(std::rc::Rc::clone(&slot));
        let (window, display, preference) = (
            Arc::clone(&self.window),
            self.display.clone(),
            self.preference,
        );
        wasm_bindgen_futures::spawn_local(async move {
            let opened = open_gpu(Arc::clone(&window), display, preference).await;
            *slot.borrow_mut() = Some(opened);
            window.request_redraw();
        });
        false
    }

    /// Keep the drawable area and its logical size in sync.
    fn resize_main(&mut self, measured: winit::dpi::PhysicalSize<u32>) {
        let (size, scale) = main_pixels(&self.window, measured, &self.gpu);
        // Android keeps the measured size until it regains the surface.
        if let Some(surface) = self
            .surface
            .as_mut()
            .filter(|_| size.width > 0 && size.height > 0)
        {
            surface.resize(&self.gpu, size.width, size.height);
        }
        self.info.width = size.width as f32 / scale;
        self.info.height = size.height as f32 / scale;
        self.info.scale_factor = scale;
        self.window.request_redraw();
    }

    /// Takes up a size the main window has that no event told of (see
    /// [`WindowSurface::follow`]). A page and a phone size it themselves.
    fn follow_main(&mut self) {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        {
            let size = self.window.inner_size();
            let gpu = &self.gpu;
            if (self.surface.as_mut()).is_some_and(|surface| surface.follow(gpu, size.into())) {
                let scale = self.window.scale_factor() as f32;
                self.info.width = size.width as f32 / scale;
                self.info.height = size.height as f32 / scale;
                self.info.scale_factor = scale;
            }
        }
    }

    /// Makes the painter and every window's surface on `gpu`, just opened
    /// with `surface` for the main window; `false` when it cannot draw.
    fn adopt_gpu(&mut self, gpu: GpuContext, surface: wgpu::Surface<'static>) -> bool {
        let (size, _) = main_pixels(&self.window, self.window.inner_size(), &gpu);
        let Ok(surface) = WindowSurface::new(surface, &gpu, size.width.max(1), size.height.max(1))
        else {
            return false;
        };
        self.painter.renew(&gpu, surface.format());
        self.surface = Some(surface);
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        {
            self.viewports.borrow_mut().renew_surfaces(&gpu);
            for tracked in self.windows.iter_mut() {
                let window = &tracked.native.window;
                let size = window.inner_size();
                tracked.native.surface = gpu
                    .instance
                    .create_surface(Arc::clone(window))
                    .ok()
                    .and_then(|surface| {
                        WindowSurface::new(surface, &gpu, size.width.max(1), size.height.max(1))
                            .ok()
                    });
            }
        }
        self.gpu = gpu;
        true
    }

    /// Makes the window's surface again, for a window the system gave back.
    fn renew_surface(&mut self) -> Result<(), PlatformError> {
        let surface = self
            .gpu
            .instance
            .create_surface(Arc::clone(&self.window))
            .map_err(|error| PlatformError::Gpu(error.to_string()))?;
        let size = self.window.inner_size();
        self.surface = Some(WindowSurface::new(
            surface,
            &self.gpu,
            size.width.max(1),
            size.height.max(1),
        )?);
        Ok(())
    }

    /// Opens the window (in the browser, takes the page's canvas).
    fn open_window(
        event_loop: &ActiveEventLoop,
        options: &DesktopOptions,
    ) -> Result<OpenedWindow, PlatformError> {
        let attributes = Window::default_attributes()
            .with_title(options.title.clone())
            .with_window_icon(pixel_icon(options));
        // The page sizes the canvas; a window sizes itself.
        #[cfg(target_arch = "wasm32")]
        let attributes = web_attributes(attributes);
        #[cfg(not(target_arch = "wasm32"))]
        let attributes = attributes
            .with_inner_size(LogicalSize::new(options.width, options.height))
            .with_min_inner_size(LogicalSize::new(360.0, 480.0))
            .with_decorations(options.decorations);
        create_window(event_loop, system_attributes(attributes, options))
    }

    /// Opens the window and its GPU, waiting for the GPU (not in the
    /// browser, where nothing may wait).
    #[cfg(not(target_arch = "wasm32"))]
    fn create(
        event_loop: &ActiveEventLoop,
        options: &DesktopOptions,
    ) -> Result<Self, PlatformError> {
        let window = Self::open_window(event_loop, options)?;
        let (gpu, surface) = pollster::block_on(open_gpu(
            Arc::clone(&window.window),
            event_loop.owned_display_handle(),
            options.gpu,
        ))?;
        Self::assemble(event_loop, window, gpu, surface, options)
    }

    /// The host for a window whose GPU is open.
    fn assemble(
        event_loop: &ActiveEventLoop,
        opened: OpenedWindow,
        gpu: GpuContext,
        surface: wgpu::Surface<'static>,
        options: &DesktopOptions,
    ) -> Result<Self, PlatformError> {
        let window = opened.window;
        let (size, scale) = main_pixels(&window, window.inner_size(), &gpu);
        let surface = WindowSurface::new(surface, &gpu, size.width, size.height)?;
        let painter = EguiPainter::new(&gpu, surface.format());

        let ctx = egui::Context::default();
        let egui = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            event_loop,
            Some(scale),
            window.theme(),
            Some(painter.max_texture_side()),
        );
        // The browser's own copy, cut and paste events carry the clipboard
        // (`crate::web::page`); the keys alone would paste only Sue's copies.
        #[cfg(target_arch = "wasm32")]
        let egui = {
            let mut egui = egui;
            egui.set_clipboard_shortcuts(false);
            // The canvas may have received focus before the GPU and egui
            // were ready. Focusing it again won't send a second event.
            egui.egui_input_mut().focused = crate::web::page::canvas_focused();
            egui
        };

        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        let viewports = {
            let viewports = crate::viewports::Shared::default();
            viewports.borrow_mut().app_id.clone_from(&options.app_id);
            #[cfg(target_os = "windows")]
            {
                viewports.borrow_mut().disable_ole = opened.drops.is_none();
            }
            crate::viewports::install(&ctx, &viewports);
            viewports
        };
        let os = OsFamily::current();
        let paths = PlatformPaths::detect()?;
        let refresh_hz = window
            .current_monitor()
            .and_then(|monitor| monitor.refresh_rate_millihertz())
            .map_or(HardwareCapabilities::DEFAULT_REFRESH_HZ, |millihertz| {
                millihertz.div_ceil(1000)
            });
        #[cfg_attr(not(target_arch = "wasm32"), allow(unused_mut))]
        let mut capabilities = gpu.describe(HardwareCapabilities {
            display_refresh_hz: refresh_hz,
            ..HardwareCapabilities::probe_portable()
        });
        // Phones and tablets by their shorter side; computers are desktops.
        // A browser is a phone or tablet when touch is how it is used, and
        // a desktop when a phone's browser was asked for the desktop site.
        let shorter_side = size.width.min(size.height) as f32 / scale;
        #[cfg(not(target_arch = "wasm32"))]
        let form_factor = FormFactor::classify(os, shorter_side);
        #[cfg(target_arch = "wasm32")]
        let form_factor = {
            capabilities.touch = crate::web::page::touch_screen();
            FormFactor::for_page(
                capabilities.touch,
                FormFactor::mobile_agent(&crate::web::page::user_agent()),
                crate::web::page::screen_side(),
                crate::web::page::canvas_size().map(|[w, h]| w.min(h) as f32),
                shorter_side,
            )
        };
        let info = SurfaceInfo {
            id: MAIN_SURFACE,
            title: options.title.clone(),
            width: size.width as f32 / scale,
            height: size.height as f32 / scale,
            scale_factor: scale,
            safe_area: SafeAreaInsets::default(),
        };
        Ok(Self {
            #[cfg(target_os = "windows")]
            drops: opened.drops,
            #[cfg(target_os = "windows")]
            icon_source: None,
            window,
            gpu,
            surface: Some(surface),
            painter,
            egui,
            ctx,
            os,
            form_factor,
            capabilities,
            paths,
            info,
            #[cfg(target_os = "ios")]
            ios_bars: SafeAreaInsets::ZERO,
            clear: egui::Color32::BLACK,
            repaint_at: None,
            exit_requested: false,
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            modifiers_held: winit::keyboard::ModifiersState::default(),
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            viewports,
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            windows: crate::windows::WindowSet::new(),
            close_asked: Vec::new(),
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            options: options.clone(),
            display: event_loop.owned_display_handle(),
            preference: options.gpu,
            #[cfg(target_arch = "wasm32")]
            renewing: None,
            pen: crate::stylus::Router::default(),
            #[cfg(target_os = "android")]
            android_contacts: android_input::Contacts::default(),
            #[cfg(any(target_os = "windows", target_arch = "wasm32"))]
            pen_contacts: pen_contacts::Contacts::default(),
            #[cfg(target_os = "windows")]
            ink: crate::ink_pen::InkHistory::default(),
            #[cfg(target_os = "windows")]
            tablet: None,
            #[cfg(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "openbsd",
                target_os = "netbsd",
                target_os = "dragonfly"
            ))]
            xinput: None,
            #[cfg(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "openbsd",
                target_os = "netbsd",
                target_os = "dragonfly"
            ))]
            wayland_pen: None,
        })
    }

    /// The GPU objects.
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// The egui context of the window.
    #[must_use]
    pub fn egui(&self) -> &egui::Context {
        &self.ctx
    }

    /// Uploads images for the interface (see [`crate::TextureUpload`]).
    pub fn textures(&mut self) -> &mut EguiPainter {
        &mut self.painter
    }

    /// The window's logical size and scale.
    #[must_use]
    pub fn window_info(&self) -> &SurfaceInfo {
        &self.info
    }

    /// How many windows this system gives Sue: where it is
    /// [`WindowSupport::One`], [`DesktopApp::windows`] opens nothing and
    /// the application draws them inside the main window.
    #[must_use]
    pub fn window_support(&self) -> WindowSupport {
        WindowSupport::current()
    }

    /// The size and scale of the window named `key`, while it is open.
    #[must_use]
    pub fn sue_window(&self, key: &str) -> Option<&SurfaceInfo> {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        return self.windows.by_key(key).map(|tracked| &tracked.info);
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        {
            let _ = key;
            None
        }
    }

    /// Where the window named `key` is on the desktop: its top left
    /// corner, in the desktop's pixels, while it is open (to open it there
    /// again with [`WindowSpec::at`]).
    #[must_use]
    pub fn sue_window_at(&self, key: &str) -> Option<[i32; 2]> {
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        return self.windows.by_key(key).and_then(|tracked| {
            let at = tracked.native.window.outer_position().ok()?;
            Some([at.x, at.y])
        });
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        {
            let _ = key;
            None
        }
    }

    /// The screens the desktop has, the main window's first, so a window
    /// can be opened on another one ([`WindowSpec::at`]).
    #[must_use]
    pub fn screens(&self) -> Vec<crate::windows::Screen> {
        let current = self.window.current_monitor();
        let mut screens: Vec<(bool, crate::windows::Screen)> = self
            .window
            .available_monitors()
            .map(|monitor| {
                // Pixels, not points: screens of different scales share
                // no points, so a point would name two places.
                let at = monitor.position();
                let size = monitor.size();
                let main = current.as_ref() == Some(&monitor);
                (
                    main,
                    crate::windows::Screen {
                        name: monitor.name().unwrap_or_default(),
                        at: [at.x, at.y],
                        pixels: [size.width, size.height],
                        scale: monitor.scale_factor() as f32,
                    },
                )
            })
            .collect();
        screens.sort_by_key(|(main, _)| !*main);
        screens.into_iter().map(|(_, screen)| screen).collect()
    }

    /// Replace the main and extra application window icons. The provider
    /// receives a requested side in physical pixels and returns square
    /// RGBA8 pixels and their actual side. Call when the artwork changes.
    /// Windows also requests new sizes on a change of monitor scale.
    /// X11 takes one large bitmap. Other systems use the app package.
    pub fn set_window_icons(&mut self, pixels: impl Fn(u32) -> Option<(Vec<u8>, u32)> + 'static) {
        #[cfg(target_os = "windows")]
        {
            self.icon_source = Some(Box::new(pixels));
            let source = self.icon_source.as_deref();
            windows_icons(&self.window, self.window.scale_factor(), source);
            for other in self.windows.iter() {
                let window = &other.native.window;
                windows_icons(window, window.scale_factor(), source);
            }
        }
        #[cfg(not(any(
            target_os = "windows",
            target_arch = "wasm32",
            target_os = "android",
            target_os = "ios"
        )))]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if self.window.window_handle().is_ok_and(|handle| {
                matches!(
                    handle.as_raw(),
                    RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
                )
            }) && let Some(bitmap) = pixels(256)
                && self.options.icon.as_ref() != Some(&bitmap)
                && let Ok(icon) = Icon::from_rgba(bitmap.0.clone(), bitmap.1, bitmap.1)
            {
                self.options.icon = Some(bitmap);
                self.window.set_window_icon(Some(icon.clone()));
                for other in self.windows.iter() {
                    other.native.window.set_window_icon(Some(icon.clone()));
                }
            }
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        let _ = pixels;
    }

    /// The color behind everything egui draws.
    pub fn set_clear_color(&mut self, color: egui::Color32) {
        self.clear = color;
    }

    /// Asks the loop to end after this event.
    pub fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Handles a Wayland pen's events that arrived (opening the tablet on
    /// the first call); `true` when there were any, so a frame should
    /// draw them.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    fn poll_wayland_pen(&mut self) -> bool {
        let window = &self.window;
        let pen = self
            .wayland_pen
            .get_or_insert_with(|| crate::wayland_pen::Tablet::open(window));
        match pen.as_mut().map(crate::wayland_pen::Tablet::poll) {
            Some(Some(news)) => news,
            Some(None) => {
                // The connection failed: let go of it now, while the
                // display is still there.
                *pen = None;
                false
            }
            None => false,
        }
    }

    /// The loop is about to sleep: a Wayland pen's events wake it through
    /// `proxy` (winit alone would not, see `crate::wayland_pen`).
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    fn arm_wayland_pen(&mut self, proxy: &winit::event_loop::EventLoopProxy<Wake>) {
        if let Some(Some(pen)) = self.wayland_pen.as_mut() {
            pen.arm(proxy);
        }
    }

    /// Lets go of the Wayland pen before winit's event loop (which owns the
    /// display it uses) ends: dropped while the loop still runs, leaked if
    /// the loop is already gone.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    fn release_wayland_pen(&mut self, loop_running: bool) {
        if let Some(Some(pen)) = self.wayland_pen.replace(None) {
            if loop_running {
                drop(pen);
            } else {
                std::mem::forget(pen);
            }
        }
    }

    /// Copy, cut and paste shortcuts (Ctrl, or Command on a Mac, with C, X
    /// or V) pressed while no text field has the keyboard. Left to
    /// egui-winit they would become its Copy, Cut and Paste events, which
    /// no shortcut ever sees, and its Paste only fires when the system
    /// clipboard holds text, while Sue Paint keeps copied pixels inside the
    /// app. So the press is handed to egui as the plain key with its
    /// modifiers. Returns whether the event was used up here.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    fn clipboard_shortcut(&mut self, event: &OsWindowEvent) -> bool {
        let OsWindowEvent::KeyboardInput {
            event: key_event, ..
        } = event
        else {
            return false;
        };
        let down = key_event.state == winit::event::ElementState::Pressed;
        if !down || self.ctx.egui_wants_keyboard_input() {
            return false;
        }
        let Some(letter) = clipboard_letter(&key_event.logical_key) else {
            return false;
        };
        let mods = self.modifiers_held;
        let mac = cfg!(target_os = "macos");
        let command_key = if mac {
            mods.super_key()
        } else {
            mods.control_key()
        };
        // With Alt as well it is another shortcut (or AltGr typing a letter).
        if mods.alt_key() || !command_key {
            return false;
        }
        let mut modifiers = egui::Modifiers::NONE;
        modifiers.ctrl = mods.control_key();
        modifiers.shift = mods.shift_key();
        modifiers.mac_cmd = mac && mods.super_key();
        modifiers.command = command_key;
        let queued = egui::Event::Key {
            key: letter,
            physical_key: None,
            pressed: true,
            repeat: key_event.repeat,
            modifiers,
        };
        self.egui.egui_input_mut().events.push(queued);
        true
    }

    /// Hands one of the main window's mouse or touch events to the pen's
    /// sample stream, as egui will see it (in its points), with the time
    /// it arrived: a mouse and a touch are sources of the stream too, and
    /// a pen whose packets do not say where it is in the window is placed
    /// along the pointer's path. A suppressed palm must also skip egui.
    fn route_pointer(&mut self, event: &OsWindowEvent) -> bool {
        use winit::event::{ElementState, Force, MouseButton, TouchPhase};
        #[cfg(any(target_os = "windows", target_arch = "wasm32"))]
        if matches!(event, OsWindowEvent::Focused(false)) {
            self.cancel_pen_contacts();
        }
        let relevant = matches!(
            event,
            OsWindowEvent::CursorMoved { .. }
                | OsWindowEvent::CursorLeft { .. }
                | OsWindowEvent::MouseInput { .. }
                | OsWindowEvent::Touch(_)
        );
        if !relevant {
            return true;
        }
        let now = crate::time::since_start().as_secs_f64();
        let scale = egui_winit::pixels_per_point(&self.ctx, &self.window);
        let point =
            |at: winit::dpi::PhysicalPosition<f64>| [at.x as f32 / scale, at.y as f32 / scale];
        match event {
            OsWindowEvent::CursorMoved { position, .. } => self.pen.moved(point(*position), now),
            OsWindowEvent::CursorLeft { .. } => self.pen.left(),
            OsWindowEvent::MouseInput { state, button, .. } => {
                // The buttons egui makes pointer events of.
                if matches!(
                    button,
                    MouseButton::Left
                        | MouseButton::Right
                        | MouseButton::Middle
                        | MouseButton::Back
                        | MouseButton::Forward
                ) {
                    self.pen.button(
                        *button == MouseButton::Left,
                        *state == ElementState::Pressed,
                        now,
                    );
                }
            }
            OsWindowEvent::Touch(touch) => {
                let phase = match touch.phase {
                    TouchPhase::Started => egui::TouchPhase::Start,
                    TouchPhase::Moved => egui::TouchPhase::Move,
                    TouchPhase::Ended => egui::TouchPhase::End,
                    TouchPhase::Cancelled => egui::TouchPhase::Cancel,
                };
                // The force as egui reads it.
                let force = match touch.force {
                    Some(Force::Normalized(force)) => Some(force as f32),
                    Some(Force::Calibrated {
                        force,
                        max_possible_force,
                        ..
                    }) => Some((force / max_possible_force) as f32),
                    None => None,
                };
                let at = point(touch.location);
                let mut sample =
                    crate::stylus::PenSample::at(crate::stylus::PenSource::Touch, at, now);
                sample.pressure = force;
                #[cfg(target_os = "android")]
                {
                    sample.eraser = self.android_contacts.eraser(touch.id);
                }
                // A Windows Ink pen: the packet's own pressure, lean, twist
                // and time, which winit's event does not keep when one
                // message stands for several packets.
                #[cfg(target_os = "windows")]
                let history = sue_winpen::pen_history(touch.id as u32);
                #[cfg(target_os = "windows")]
                let identified = !history.is_empty();
                // The browser delivers pens separately as mouse events.
                // Finger contacts can carry nonzero pressure too.
                #[cfg(target_arch = "wasm32")]
                let identified = false;
                #[cfg(target_os = "windows")]
                if let Ok(origin) = self.window.inner_position()
                    && let Some(packet) = self.ink.take(
                        touch.id,
                        [touch.location.x, touch.location.y],
                        [origin.x, origin.y],
                        history,
                        now,
                    )
                {
                    if packet.pressure.is_some() || force.is_none() {
                        sample.pressure = packet.pressure.or(force);
                    }
                    sample.tilt = packet.tilt;
                    sample.twist = packet.twist;
                    sample.eraser = packet.eraser;
                    sample.time = packet.time;
                }
                #[cfg(any(target_os = "windows", target_arch = "wasm32"))]
                if !self.route_contact(*touch, identified, sample.time) {
                    return false;
                }
                let pen = &mut self.pen;
                crate::stylus::real(|stream| pen.touch_sample(stream, touch.id, phase, sample));
            }
            _ => {}
        }
        true
    }

    /// Builds, paints and presents one frame.
    fn frame<A: DesktopApp>(&mut self, app: &mut A) {
        if !self.gpu_ready() {
            return;
        }
        // A WinTab tablet's packets since the last frame. The context
        // opens on the first frame, once the window is shown.
        #[cfg(target_os = "windows")]
        {
            let window = &self.window;
            let tablet = self
                .tablet
                .get_or_insert_with(|| crate::wintab_pen::Tablet::open(window));
            if let Some(tablet) = tablet {
                tablet.poll(crate::time::since_start().as_secs_f64());
            }
        }
        // A pen tablet under X11 or XWayland, the same way.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            let window = &self.window;
            let tablet = self
                .xinput
                .get_or_insert_with(|| crate::xinput_pen::Tablet::open(window));
            if tablet.as_mut().is_some_and(|tablet| !tablet.poll()) {
                *tablet = None;
            }
        }
        // A pen under Wayland: its newest events too.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        self.poll_wayland_pen();
        self.follow_main();
        #[cfg_attr(
            not(any(target_os = "android", target_os = "ios", target_arch = "wasm32")),
            allow(unused_mut)
        )]
        let mut raw = self.egui.take_egui_input(&self.window);
        #[cfg(target_os = "windows")]
        if let Some(drops) = &self.drops {
            drops.input(&self.ctx, &self.window, &mut raw);
        }
        // Where the window is, so a dialog's own window opens over it.
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        egui_winit::update_viewport_info(
            raw.viewports.entry(egui::ViewportId::ROOT).or_default(),
            &self.ctx,
            &self.window,
            false,
        );
        #[cfg(target_os = "android")]
        if let Some(bars) = self.android_insets() {
            self.info.safe_area = bars;
            raw.screen_rect = raw
                .screen_rect
                .map(|screen| mobile_rect(screen, bars, 0., self.ctx.zoom_factor()));
        }
        #[cfg(target_os = "ios")]
        {
            // Apply UIKit's insets here once, together with the keyboard.
            if let Some(egui::SafeAreaInsets(bars)) = raw.safe_area_insets.take() {
                self.ios_bars = SafeAreaInsets {
                    top: bars.top,
                    right: bars.right,
                    bottom: bars.bottom,
                    left: bars.left,
                };
            }
            let keyboard = sue_ios::keyboard_inset();
            self.info.safe_area.bottom = keyboard;
            raw.screen_rect = raw
                .screen_rect
                .map(|screen| mobile_rect(screen, self.ios_bars, keyboard, self.ctx.zoom_factor()));
        }
        // The page's clipboard events, and files dropped on it (staged).
        #[cfg(target_arch = "wasm32")]
        {
            // Pointer positions already use the page density. The observer's
            // initial (or CSS-only) buffer must not shrink egui's hit area.
            let size = [self.info.width, self.info.height];
            let zoom = self.ctx.zoom_factor();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::from(size) / zoom);
            self.info.safe_area = crate::web::page::insets::bars(size);
            raw.screen_rect = Some(mobile_rect(screen, self.info.safe_area, 0., zoom));
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(self.info.scale_factor);
            let (events, dropped) = crate::web::page::take_input(&self.ctx);
            raw.events.extend(events);
            crate::web::ime::input(&self.ctx, &mut raw);
            raw.dropped_files
                .extend(dropped.into_iter().map(crate::web::page::Staged::handle));
        }
        // The pen's pointer events under Wayland, in egui's points.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if let Some(Some(pen)) = self.wayland_pen.as_mut() {
            let scale = self.window.scale_factor() as f32
                / egui_winit::pixels_per_point(&self.ctx, &self.window);
            // The keys held, as egui last heard of them.
            let modifiers = self.ctx.input(|input| input.modifiers);
            raw.events.extend(pen.take_events(scale, modifiers));
        }
        // Everything the pointer, the touches and the pens did since the
        // last frame becomes this frame's pen samples.
        self.pen.flush_frame();
        let ctx = self.ctx.clone();
        let mut output = ctx.run_ui(raw, |ui| {
            app.ui(ui, self);
            #[cfg(target_arch = "wasm32")]
            crate::web::ime::finish_tap(ui.ctx());
            // The other windows stay known to egui while they are open.
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            crate::windows::keep(ui.ctx(), &app.windows());
        });
        // The pen's samples went with this frame's events.
        crate::stylus::finish_frame();
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if let Some(Some(pen)) = self.wayland_pen.as_mut() {
            // A pen near the window shows the cursor the mouse would.
            pen.set_cursor(output.platform_output.cursor_icon);
        }
        #[cfg(target_arch = "wasm32")]
        crate::web::ime::output(&self.ctx, &output.platform_output);
        #[cfg(target_arch = "wasm32")]
        for command in &output.platform_output.commands {
            match command {
                egui::OutputCommand::CopyText(text) => {
                    let _ = crate::web::page::copy_text(text);
                }
                egui::OutputCommand::OpenUrl(open) => {
                    let _ = crate::web::page::open_url(&open.url);
                }
                _ => {}
            }
        }
        // Android's clipboard is reached through Sue's activity, not
        // egui-winit.
        #[cfg(target_os = "android")]
        for command in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                let _ = crate::android::copy_text(text);
            }
        }
        self.egui
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        // What Sue asks of the main window: its title, and, with Sue's own
        // frame, moving, resizing, minimizing and maximizing it.
        main_window_commands(&self.window, &ctx, &output);
        // What it asked of the other windows (to come to the front), and
        // of its dialogs' own windows (moved by their title bars).
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        {
            self.window_commands(&output);
            self.viewports.borrow_mut().run_commands(&ctx, &output);
            self.windows
                .after_pass(&output, None, app.revision(), Instant::now());
        }
        let delay = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |viewport| viewport.repaint_delay);
        // Anything past a day is egui's "never".
        self.repaint_at = (delay < Duration::from_secs(86_400)).then(|| Instant::now() + delay);
        // The windows of their own first: their textures came first.
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        self.viewports.borrow_mut().paint(
            &self.gpu,
            &mut self.painter,
            &ctx,
            self.clear,
            egui::ViewportId::ROOT,
        );
        let Some(surface) = self.surface.as_mut() else {
            // No window to draw into: keep egui's textures in step.
            self.painter.apply_textures(output.textures_delta);
            return;
        };
        let (width, height) = surface.size();
        match surface.acquire(&self.gpu) {
            Some(frame) => {
                let view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                self.painter.paint(
                    &ctx,
                    &view,
                    [width, height],
                    self.clear,
                    output.shapes,
                    output.textures_delta,
                    output.pixels_per_point,
                );
                self.window.pre_present_notify();
                self.gpu.queue.present(frame);
            }
            None => {
                // Keep egui's textures in step and try again next frame.
                self.painter.apply_textures(output.textures_delta);
                self.repaint_at = Some(Instant::now() + Duration::from_millis(16));
            }
        }
    }
}

/// The application's other windows: opening, closing, their events and
/// their frames.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
impl DesktopHost {
    /// Opens, closes and retitles windows so they are `wanted`. A window
    /// the system will not open is reported closed to the application.
    fn sync_windows(&mut self, event_loop: &ActiveEventLoop, wanted: &[WindowSpec]) {
        let plan = self.windows.plan(wanted);
        if plan.is_empty() {
            return;
        }
        for surface in &plan.close {
            // Dropping the system window closes it; the windows of its
            // dialogs go with it.
            if let Some(gone) = self.windows.remove(*surface) {
                self.viewports
                    .borrow_mut()
                    .forget_window(gone.spec.viewport());
            }
        }
        for (surface, title) in &plan.retitle {
            if let Some(tracked) = self.windows.get(*surface) {
                tracked.native.window.set_title(title);
            }
            self.windows.retitle(*surface, title);
        }
        for spec in plan.open {
            match self.open_os_window(event_loop, &spec) {
                Ok((window, size, scale)) => {
                    window.window.request_redraw();
                    self.windows.insert(spec, window, size, scale);
                }
                Err(_) => self.close_asked.push(spec.key),
            }
        }
    }

    /// Opens the system window for `spec`, with Sue's frame where Sue
    /// draws the frames, and its GPU surface; its size in points and its
    /// scale.
    fn open_os_window(
        &self,
        event_loop: &ActiveEventLoop,
        spec: &WindowSpec,
    ) -> Result<(OsWindow, [f32; 2], f32), PlatformError> {
        let mut attributes = Window::default_attributes()
            .with_title(spec.title.clone())
            .with_window_icon(pixel_icon(&self.options))
            .with_inner_size(LogicalSize::new(spec.size[0], spec.size[1]))
            .with_min_inner_size(LogicalSize::new(240.0, 160.0))
            .with_decorations(self.options.decorations);
        if let Some([x, y]) = spec.at {
            attributes = attributes.with_position(winit::dpi::PhysicalPosition::new(x, y));
        }
        let attributes = system_attributes(attributes, &self.options);
        let opened = create_window(event_loop, attributes)?;
        let window = opened.window;
        // Set both icons before the taskbar first sees the new window.
        #[cfg(target_os = "windows")]
        {
            windows_icons(&window, window.scale_factor(), self.icon_source.as_deref());
            window.set_visible(true);
        }
        let physical = window.inner_size();
        let surface = self
            .gpu
            .instance
            .create_surface(Arc::clone(&window))
            .ok()
            .and_then(|surface| {
                WindowSurface::new(
                    surface,
                    &self.gpu,
                    physical.width.max(1),
                    physical.height.max(1),
                )
                .ok()
            });
        let scale = window.scale_factor() as f32;
        let state = egui_winit::State::new(
            self.ctx.clone(),
            spec.viewport(),
            event_loop,
            Some(scale),
            window.theme(),
            Some(self.painter.max_texture_side()),
        );
        let size = [
            physical.width as f32 / scale,
            physical.height as f32 / scale,
        ];
        Ok((
            OsWindow {
                #[cfg(target_os = "windows")]
                drops: opened.drops,
                window,
                surface,
                state,
            },
            size,
            scale,
        ))
    }

    /// Hands an event to the application's window it is for; `None` when
    /// it is not one of them.
    fn other_window_event(
        &mut self,
        window_id: WindowId,
        event: &OsWindowEvent,
    ) -> Option<WindowEventOutcome> {
        let gpu = &self.gpu;
        let tracked = self
            .windows
            .find_mut(|native| native.window.id() == window_id)?;
        let surface = tracked.surface;
        #[cfg(target_os = "windows")]
        track_file_point(
            &self.ctx,
            &tracked.native.window,
            &mut tracked.native.state,
            event,
        );
        let response = tracked
            .native
            .state
            .on_window_event(&tracked.native.window, event);
        let mut outcome = WindowEventOutcome {
            surface,
            // egui asks to repaint after the redraw itself too; answering
            // that one would draw forever.
            redraw: response.repaint && !matches!(event, OsWindowEvent::RedrawRequested),
            draw_now: false,
            close: None,
        };
        let mut resized = None;
        match event {
            OsWindowEvent::CloseRequested => {
                outcome.close = Some(tracked.spec.key.clone());
            }
            OsWindowEvent::Resized(size) => {
                if let Some(surface) = tracked
                    .native
                    .surface
                    .as_mut()
                    .filter(|_| size.width > 0 && size.height > 0)
                {
                    surface.resize(gpu, size.width, size.height);
                }
                let scale = tracked.native.window.scale_factor() as f32;
                resized = Some((
                    [size.width as f32 / scale, size.height as f32 / scale],
                    scale,
                ));
            }
            OsWindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                // Moved to a screen of another scale: `Resized` follows
                // with its size in pixels there.
                #[cfg(target_os = "windows")]
                windows_icons(
                    &tracked.native.window,
                    *scale_factor,
                    self.icon_source.as_deref(),
                );
                let scale = *scale_factor as f32;
                let size = tracked.native.window.inner_size();
                resized = Some((
                    [size.width as f32 / scale, size.height as f32 / scale],
                    scale,
                ));
            }
            OsWindowEvent::RedrawRequested => outcome.draw_now = true,
            _ => {}
        }
        if let Some((points, scale)) = resized {
            self.windows.resized(surface, points, scale);
            outcome.redraw = true;
        }
        Some(outcome)
    }

    /// Builds, paints and presents one frame of the application's window
    /// `surface`: its own input, its own pass, its own surface.
    fn other_frame<A: DesktopApp>(&mut self, surface: crate::SurfaceId, app: &mut A) {
        if !self.gpu_ready() {
            return;
        }
        let ctx = self.ctx.clone();
        let gpu = &self.gpu;
        let Some((key, raw)) = self.windows.get_mut(surface).map(|tracked| {
            let native = &mut tracked.native;
            let size = native.window.inner_size();
            if (native.surface.as_mut()).is_some_and(|surface| surface.follow(gpu, size.into())) {
                let scale = native.window.scale_factor() as f32;
                tracked.info.width = size.width as f32 / scale;
                tracked.info.height = size.height as f32 / scale;
                tracked.info.scale_factor = scale;
            }
            let mut raw = native.state.take_egui_input(&native.window);
            #[cfg(target_os = "windows")]
            if let Some(drops) = &native.drops {
                drops.input(&ctx, &native.window, &mut raw);
            }
            egui_winit::update_viewport_info(
                raw.viewports.entry(tracked.spec.viewport()).or_default(),
                &ctx,
                &native.window,
                false,
            );
            (tracked.spec.key.clone(), raw)
        }) else {
            return;
        };
        let before = app.revision();
        let mut output = crate::windows::window_pass(&ctx, &key, raw, |ui| {
            app.window_ui(&key, ui, self);
        });
        let after = app.revision();
        if after != before {
            // What the main window shows changed in this one.
            self.window.request_redraw();
        }
        let viewport = crate::windows::viewport_of(&key);
        let platform = std::mem::take(&mut output.platform_output);
        if let Some(tracked) = self.windows.get_mut(surface) {
            tracked
                .native
                .state
                .handle_platform_output(&tracked.native.window, platform);
        }
        // What it asked of the main window (a frame or a title).
        main_window_commands(&self.window, &ctx, &output);
        // Its title bar's moves and buttons, and what it asked of others
        // and of its dialogs' own windows.
        self.window_commands(&output);
        self.viewports.borrow_mut().run_commands(&ctx, &output);
        self.windows
            .after_pass(&output, Some(surface), after, Instant::now());
        // Its dialogs first: their textures came first.
        self.viewports
            .borrow_mut()
            .paint(&self.gpu, &mut self.painter, &ctx, self.clear, viewport);
        let target = self.windows.get_mut(surface).and_then(|tracked| {
            let surface = tracked.native.surface.as_mut()?;
            let size = surface.size();
            surface
                .acquire(&self.gpu)
                .map(|frame| (frame, size, Arc::clone(&tracked.native.window)))
        });
        match target {
            Some((frame, (width, height), window)) => {
                let view = frame
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                self.painter.paint(
                    &ctx,
                    &view,
                    [width, height],
                    self.clear,
                    output.shapes,
                    output.textures_delta,
                    output.pixels_per_point,
                );
                window.pre_present_notify();
                self.gpu.queue.present(frame);
            }
            None => {
                // Keep egui's textures in step and try again soon.
                self.painter.apply_textures(output.textures_delta);
                if let Some(tracked) = self.windows.get_mut(surface) {
                    tracked.repaint_at = Some(Instant::now() + Duration::from_millis(16));
                }
            }
        }
    }

    /// Carries out what a frame asked of the application's windows:
    /// moving and resizing them with Sue's frame, its buttons, coming to
    /// the front.
    fn window_commands(&mut self, output: &egui::FullOutput) {
        for tracked in self.windows.iter_mut() {
            let Some(viewport) = output.viewport_output.get(&tracked.spec.viewport()) else {
                continue;
            };
            if viewport.commands.is_empty() {
                continue;
            }
            let mut info = egui::ViewportInfo::default();
            egui_winit::process_viewport_commands(
                &self.ctx,
                &mut info,
                viewport.commands.iter().cloned(),
                &tracked.native.window,
                &mut Vec::new(),
            );
            if info.events.contains(&egui::ViewportEvent::Close) {
                self.close_asked.push(tracked.spec.key.clone());
            }
            tracked.native.window.request_redraw();
        }
    }

    /// Asks the application's windows that are due to draw for a frame:
    /// egui wants one, or what they show changed. The soonest one wants
    /// to later.
    fn wake_windows(&mut self, revision: u64) -> Option<Instant> {
        for surface in self.windows.due(Instant::now(), revision) {
            if let Some(tracked) = self.windows.get(surface) {
                tracked.native.window.request_redraw();
            }
        }
        self.windows.next_wake()
    }

    /// Asks the application's window `surface` for a frame.
    fn request_window_redraw(&self, surface: crate::SurfaceId) {
        if let Some(tracked) = self.windows.get(surface) {
            tracked.native.window.request_redraw();
        }
    }

    /// Asks the window whose frames draw `viewport` for a frame: the main
    /// window, or one of the application's other windows.
    fn request_viewport_redraw(&self, viewport: egui::ViewportId) {
        match self
            .windows
            .iter()
            .find(|tracked| tracked.spec.viewport() == viewport)
        {
            Some(tracked) => tracked.native.window.request_redraw(),
            None => self.window.request_redraw(),
        }
    }
}

/// What an event of one of the application's other windows calls for.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
struct WindowEventOutcome {
    surface: crate::SurfaceId,
    /// Draw it again.
    redraw: bool,
    /// Draw it now (the system asked).
    draw_now: bool,
    /// The person closed it: tell the application, by its key.
    close: Option<String>,
}

impl PlatformHost for DesktopHost {
    fn os(&self) -> OsFamily {
        self.os
    }

    fn form_factor(&self) -> FormFactor {
        self.form_factor
    }

    fn capabilities(&self) -> &HardwareCapabilities {
        &self.capabilities
    }

    fn paths(&self) -> &PlatformPaths {
        &self.paths
    }

    fn create_surface(
        &mut self,
        _descriptor: &SurfaceDescriptor,
    ) -> Result<SurfaceInfo, PlatformError> {
        // A window needs the event loop and the application's frames: the
        // application asks for it with `DesktopApp::windows`.
        Err(PlatformError::Unsupported(
            "the desktop host opens other windows through DesktopApp::windows",
        ))
    }

    fn resize_surface(
        &mut self,
        id: SurfaceId,
        width: f32,
        height: f32,
    ) -> Result<SurfaceInfo, PlatformError> {
        if self.surface(id).is_none() {
            return Err(PlatformError::UnknownSurface(id));
        }
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return Err(PlatformError::InvalidSurface(
                "size must be positive and finite",
            ));
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        if let Some(tracked) = self.windows.get(id) {
            // `Resized` reports what the system made of it, or the next
            // frame finds it (Wayland).
            let _ = tracked
                .native
                .window
                .request_inner_size(LogicalSize::new(width, height));
            return Ok(tracked.info.clone());
        }
        // The OS may refuse or adjust the size; `Resized` reports the
        // outcome, or the next frame finds it (Wayland).
        let _ = self
            .window
            .request_inner_size(LogicalSize::new(width, height));
        Ok(self.info.clone())
    }

    fn destroy_surface(&mut self, id: SurfaceId) -> Result<(), PlatformError> {
        if id == MAIN_SURFACE {
            self.exit_requested = true;
            return Ok(());
        }
        // Another window closes as if the person closed it: the
        // application hears of it and leaves it out of its list.
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        if let Some(tracked) = self.windows.get(id) {
            self.close_asked.push(tracked.spec.key.clone());
            return Ok(());
        }
        Err(PlatformError::UnknownSurface(id))
    }

    fn surface(&self, id: SurfaceId) -> Option<&SurfaceInfo> {
        if id == MAIN_SURFACE {
            return Some(&self.info);
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        return self.windows.get(id).map(|tracked| &tracked.info);
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        None
    }

    fn poll_events(&mut self) -> Vec<InputEvent> {
        // egui receives the window's input directly.
        Vec::new()
    }
}

/// Opens the main window and runs `app` until the window closes.
///
/// # Errors
/// Window, GPU or application start-up failures.
///
/// In the browser it returns at once: the page's own loop runs `app`, and
/// a failure to start is shown on the page's loading screen.
pub fn run_desktop<A: DesktopApp + 'static>(
    app: A,
    options: DesktopOptions,
) -> Result<(), PlatformError> {
    crate::serve_interface_first();
    #[cfg(target_os = "android")]
    let event_loop = {
        use winit::platform::android::EventLoopBuilderExtAndroid;
        let android = crate::android::app().ok_or_else(|| {
            PlatformError::Window("Android did not hand Sue its activity".to_owned())
        })?;
        EventLoop::builder()
            .with_android_app(android)
            .build()
            .map_err(|error| PlatformError::Window(error.to_string()))?
    };
    #[cfg(target_arch = "wasm32")]
    crate::web::page::catch_panics();
    #[cfg(target_arch = "wasm32")]
    let event_loop = EventLoop::<Wake>::with_user_event()
        .build()
        .map_err(|error| PlatformError::Window(error.to_string()))?;
    #[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
    let event_loop = {
        #[cfg_attr(
            not(any(
                target_os = "linux",
                target_os = "freebsd",
                target_os = "openbsd",
                target_os = "netbsd",
                target_os = "dragonfly"
            )),
            allow(unused_mut)
        )]
        let mut builder = EventLoop::builder();
        // Under Wayland with a pen tablet: XWayland, which passes the pen on.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        crate::xinput_pen::choose_display_server(&mut builder);
        builder
            .build()
            .map_err(|error| PlatformError::Window(error.to_string()))?
    };
    event_loop.set_control_flow(ControlFlow::Wait);
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
    let mut runner = Runner {
        app,
        options,
        host: None,
        error: None,
        last_frame: None,
        exiting: false,
        paused: false,
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_arch = "wasm32"
        ))]
        proxy: event_loop.create_proxy(),
        #[cfg(target_arch = "wasm32")]
        opening: None,
    };
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        event_loop.spawn_app(runner);
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        // A panic that unwinds out of the loop is caught only long enough
        // to let go of the Wayland pen below, then goes on as it was.
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            event_loop.run_app(&mut runner)
        }));
        // A Wayland pen still held (the loop ended without saying it was
        // exiting, or a panic unwound out of it) would outlive winit's
        // display: leak it instead.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if let Some(host) = runner.host.as_mut() {
            host.release_wayland_pen(false);
        }
        let ran = ran.unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        ran.map_err(|error| PlatformError::Window(error.to_string()))?;
        runner.error.map_or(Ok(()), Err)
    }
}

/// Opens a GPU that draws into `window`. An Android window takes one
/// graphics API: try Vulkan alone, then OpenGL ES alone, so a surface of
/// one never blocks the other. A browser offers WebGPU where it works and
/// WebGL2 otherwise (it decides before the canvas is touched, which takes
/// one kind of drawing only). On 32-bit Windows we default to OpenGL.
async fn open_gpu(
    window: Arc<Window>,
    display: winit::event_loop::OwnedDisplayHandle,
    preference: GpuPreference,
) -> Result<(GpuContext, wgpu::Surface<'static>), PlatformError> {
    let attempts: &[Option<wgpu::Backends>] = if cfg!(target_os = "android") {
        &[Some(wgpu::Backends::VULKAN), Some(wgpu::Backends::GL)]
    } else if cfg!(target_arch = "wasm32") {
        &[Some(
            wgpu::Backends::BROWSER_WEBGPU.union(wgpu::Backends::GL),
        )]
    } else {
        &[None]
    };
    let mut last_error = PlatformError::Gpu("no GPU can draw this window".to_owned());
    for backends in attempts {
        let mut descriptor =
            wgpu::InstanceDescriptor::new_with_display_handle_from_env(Box::new(display.clone()));
        crate::gpu::configure_backends(&mut descriptor);
        if let Some(backends) = backends {
            descriptor.backends = *backends;
        }
        #[cfg(target_arch = "wasm32")]
        let instance = wgpu::util::new_instance_with_webgpu_detection(descriptor).await;
        #[cfg(not(target_arch = "wasm32"))]
        let instance = wgpu::Instance::new(descriptor);
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(error) => {
                last_error = PlatformError::Gpu(error.to_string());
                continue;
            }
        };
        match GpuContext::with_instance(instance, Some(&surface), preference).await {
            Ok(gpu) => return Ok((gpu, surface)),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// What the browser hands the loop once the page's files and the GPU
/// are ready.
#[cfg(target_arch = "wasm32")]
enum Wake {
    Ready(Opened),
}

/// A GPU opened for a window, with the window's surface on it.
#[cfg(target_arch = "wasm32")]
type Opened = Result<(GpuContext, wgpu::Surface<'static>), PlatformError>;

#[cfg(not(target_arch = "wasm32"))]
type Wake = ();

/// The egui key for the letter of a copy, cut or paste shortcut, whatever
/// its case (Shift, Caps Lock); `None` for any other key.
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn clipboard_letter(key: &winit::keyboard::Key) -> Option<egui::Key> {
    let winit::keyboard::Key::Character(text) = key else {
        return None;
    };
    match text.to_ascii_lowercase().as_str() {
        "c" => Some(egui::Key::C),
        "x" => Some(egui::Key::X),
        "v" => Some(egui::Key::V),
        _ => None,
    }
}

struct Runner<A> {
    app: A,
    options: DesktopOptions,
    host: Option<DesktopHost>,
    error: Option<PlatformError>,
    /// Reaches the loop from the browser's start-up, or from the watcher
    /// that wakes it for a Wayland pen.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly",
        target_arch = "wasm32"
    ))]
    proxy: winit::event_loop::EventLoopProxy<Wake>,
    /// The canvas, while its GPU is being opened.
    #[cfg(target_arch = "wasm32")]
    opening: Option<Arc<Window>>,
    last_frame: Option<Instant>,
    exiting: bool,
    /// The system took the window away (Android in the background): nothing
    /// draws until it is given back.
    paused: bool,
}

/// What the loop does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Block until input.
    Wait,
    /// Block until input or this instant.
    WaitUntil(Instant),
    /// Request a redraw now, then block until it arrives.
    Redraw,
}

/// Combines the application's pacing with egui's next repaint. Uncapped
/// animation is paced by vsync (presenting blocks), so it redraws at once; a
/// lower cap waits for the next frame slot after `last_frame`.
fn plan_step(
    pacing: FramePacing,
    repaint_at: Option<Instant>,
    now: Instant,
    last_frame: Option<Instant>,
    display_hz: u32,
) -> Step {
    let animate = match pacing {
        FramePacing::Animate { target_hz } => Some(target_hz),
        _ => None,
    };
    if animate.is_some() || repaint_at.is_some_and(|at| at <= now) {
        let target_hz = animate.unwrap_or(display_hz).max(1);
        let interval = Duration::from_secs_f64(1.0 / f64::from(target_hz));
        return match last_frame.map(|last| last + interval) {
            Some(next) if target_hz < display_hz && next > now => Step::WaitUntil(next),
            _ => Step::Redraw,
        };
    }
    let timer = match pacing {
        FramePacing::WakeAt(at) => Some(at),
        _ => None,
    };
    [timer, repaint_at]
        .into_iter()
        .flatten()
        .min()
        .map_or(Step::Wait, Step::WaitUntil)
}

/// The main window's step, waking in time for the soonest of the other
/// windows (`wake`) too: each of those is asked for its own frame then.
fn with_windows(step: Step, wake: Option<Instant>) -> Step {
    match (step, wake) {
        (Step::Redraw, _) | (_, None) => step,
        (Step::Wait, Some(at)) => Step::WaitUntil(at),
        (Step::WaitUntil(main), Some(at)) => Step::WaitUntil(main.min(at)),
    }
}

impl<A: DesktopApp> Runner<A> {
    /// Starts the application on a new host.
    fn begin(&mut self, event_loop: &ActiveEventLoop, created: Result<DesktopHost, PlatformError>) {
        match created {
            Ok(mut host) => match self.app.start(&mut host) {
                Ok(()) => {
                    // On Windows the window is still hidden: draw its first
                    // frame, then show it, whole and with nothing left to do
                    // when the taskbar asks it for its icon.
                    #[cfg(target_os = "windows")]
                    {
                        // A runtime choice made during start wins over
                        // the executable's default.
                        if host.icon_source.is_none() {
                            windows_icons(&host.window, host.window.scale_factor(), None);
                        }
                        host.frame(&mut self.app);
                        self.last_frame = Some(Instant::now());
                        host.window.set_visible(true);
                    }
                    host.window.request_redraw();
                    self.host = Some(host);
                }
                Err(reason) => {
                    self.error = Some(PlatformError::App(reason));
                    event_loop.exit();
                }
            },
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    /// Takes the page's canvas, then reads the page's saved files and
    /// opens its GPU, which the browser only does while Sue waits for it;
    /// [`Wake::Ready`] brings them back to the loop.
    #[cfg(target_arch = "wasm32")]
    fn open_in_browser(&mut self, event_loop: &ActiveEventLoop) {
        if self.opening.is_some() {
            return;
        }
        let window = match DesktopHost::open_window(event_loop, &self.options) {
            Ok(window) => window.window,
            Err(error) => {
                crate::web::page::failed(&error.to_string());
                self.error = Some(error);
                return;
            }
        };
        self.opening = Some(Arc::clone(&window));
        let proxy = self.proxy.clone();
        let display = event_loop.owned_display_handle();
        let preference = self.options.gpu;
        wasm_bindgen_futures::spawn_local(async move {
            if let Err(why) = crate::web::store::load().await {
                // Sue runs without them; nothing will survive a reload.
                web_sys::console::warn_1(&format!("sue: no saved files: {why}").into());
            }
            let ready = open_gpu(window, display, preference).await;
            let _ = proxy.send_event(Wake::Ready(ready));
        });
    }

    fn finish(&mut self, event_loop: &ActiveEventLoop) {
        if !self.exiting {
            self.exiting = true;
            if let Some(host) = self.host.as_mut() {
                self.app.exit(host);
            }
        }
        event_loop.exit();
    }
}

/// Wires the page to the window: its clipboard, dropped files and picker
/// answers draw a frame, and the loading screen goes.
#[cfg(target_arch = "wasm32")]
fn connect_page(host: &DesktopHost) {
    use winit::platform::web::WindowExtWebSys;
    let wake = Arc::clone(&host.window);
    let through = Arc::clone(&host.window);
    crate::web::page::connect(
        move || wake.request_redraw(),
        move |pass| through.set_prevent_default(!pass),
    );
    if let Some(canvas) = host.window.canvas() {
        let _ = canvas.focus();
    }
    crate::web::page::started();
}

impl<A: DesktopApp> ApplicationHandler<Wake> for Runner<A> {
    fn new_events(&mut self, _event_loop: &ActiveEventLoop, _cause: StartCause) {}

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exiting || self.paused {
            return;
        }
        let Some(host) = self.host.as_mut() else {
            return;
        };
        // The window lays out above an on-screen keyboard: draw again as
        // soon as it comes up or goes away.
        #[cfg(target_os = "android")]
        if host.android_content_moved() {
            host.window.request_redraw();
        }
        #[cfg(target_os = "ios")]
        if host.ios_keyboard_moved() {
            host.window.request_redraw();
        }
        // A pen under Wayland: winit read its events off the socket (which
        // woke the loop) but leaves them on Sue's own queue.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if host.poll_wayland_pen() {
            host.window.request_redraw();
        }
        // The application's other windows: closings it has to hear of,
        // then open and close windows to match its list (twice, so a
        // window the system would not open is let go of at once), then
        // those due to draw are asked to.
        for _ in 0..2 {
            for key in std::mem::take(&mut host.close_asked) {
                self.app.window_close_requested(&key, host);
            }
            #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
            {
                let wanted = self.app.windows();
                host.sync_windows(event_loop, &wanted);
            }
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        let windows_wake = host.wake_windows(self.app.revision());
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        let windows_wake = None;
        let now = Instant::now();
        let mut pacing = self.app.pacing(now);
        if let FramePacing::WakeAt(at) = pacing
            && at <= now
        {
            if self.app.timer(host) {
                host.window.request_redraw();
            }
            pacing = match self.app.pacing(Instant::now()) {
                // A deadline that is still due would spin the loop: retry soon.
                FramePacing::WakeAt(at) if at <= Instant::now() => {
                    FramePacing::WakeAt(Instant::now() + Duration::from_millis(1))
                }
                other => other,
            };
        }
        let display_hz = host.capabilities.display_refresh_hz;
        let step = with_windows(
            plan_step(
                pacing,
                host.repaint_at,
                Instant::now(),
                self.last_frame,
                display_hz,
            ),
            windows_wake,
        );
        // Going to sleep: a Wayland pen's events wake the loop.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if step != Step::Redraw {
            host.arm_wayland_pen(&self.proxy);
        }
        match step {
            Step::Wait => event_loop.set_control_flow(ControlFlow::Wait),
            Step::WaitUntil(at) => event_loop.set_control_flow(ControlFlow::WaitUntil(at.raw())),
            Step::Redraw => {
                host.window.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }
        if host.exit_requested {
            self.finish(event_loop);
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // The Wayland pen's connection goes while winit's display is still
        // there.
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        if let Some(host) = self.host.as_mut() {
            host.release_wayland_pen(true);
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.paused = true;
        #[cfg(target_os = "android")]
        if self.host.is_some() {
            self.app.suspend();
        }
        // Let go of the surface now: Android takes the window away and a
        // new surface cannot connect to it while the old one is still there.
        if let Some(host) = self.host.as_mut() {
            #[cfg(target_os = "android")]
            host.cancel_android_contacts();
            host.surface = None;
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(host) = self.host.as_mut() {
            // Back from the background: the window may be new, so is its
            // surface.
            if self.paused {
                if let Err(error) = host.renew_surface() {
                    self.error = Some(error);
                    event_loop.exit();
                    return;
                }
                host.window.request_redraw();
            }
            self.paused = false;
            return;
        }
        self.paused = false;
        #[cfg(target_arch = "wasm32")]
        self.open_in_browser(event_loop);
        #[cfg(not(target_arch = "wasm32"))]
        self.begin(event_loop, DesktopHost::create(event_loop, &self.options));
    }

    /// The watcher woke the loop: something reached the Wayland socket,
    /// perhaps only a pen's events, which winit would not have woken it
    /// for. They are handled now, and drawn.
    #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    fn user_event(&mut self, _: &ActiveEventLoop, (): Wake) {
        if self.exiting || self.paused {
            return;
        }
        if let Some(host) = self.host.as_mut()
            && host.poll_wayland_pen()
        {
            host.window.request_redraw();
        }
    }

    /// The browser's start-up is done: the page's files are read and the
    /// GPU is open (or failed).
    #[cfg(target_arch = "wasm32")]
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Wake) {
        let Wake::Ready(ready) = event;
        let Some(window) = self.opening.take() else {
            return;
        };
        let created = ready.and_then(|(gpu, surface)| {
            DesktopHost::assemble(
                event_loop,
                OpenedWindow { window },
                gpu,
                surface,
                &self.options,
            )
        });
        self.begin(event_loop, created);
        match (&self.host, &self.error) {
            (Some(host), _) => connect_page(host),
            (None, Some(error)) => crate::web::page::failed(&error.to_string()),
            (None, None) => {}
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: OsWindowEvent,
    ) {
        // Only desktops have windows besides the main one.
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios"))]
        let _ = window_id;
        if self.exiting || (self.paused && matches!(event, OsWindowEvent::RedrawRequested)) {
            return;
        }
        let Some(host) = self.host.as_mut() else {
            return;
        };
        // One of the application's other windows: its own input, its own
        // frames.
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        if window_id != host.window.id() {
            if let Some(outcome) = host.other_window_event(window_id, &event) {
                if let Some(key) = outcome.close {
                    self.app.window_close_requested(&key, host);
                    // The main window shows the change (the window gone).
                    host.window.request_redraw();
                }
                if outcome.draw_now {
                    host.other_frame(outcome.surface, &mut self.app);
                    // Windows for its dialogs first shown in this frame.
                    let opened = host.viewports.borrow_mut().open_wanted(
                        event_loop,
                        &host.ctx,
                        &host.gpu,
                        host.painter.max_texture_side(),
                    );
                    if opened || outcome.redraw {
                        host.request_window_redraw(outcome.surface);
                    }
                } else if outcome.redraw {
                    host.request_window_redraw(outcome.surface);
                }
            } else {
                // A dialog's or palette's own window: it draws with the
                // frames of the window that showed it.
                let owner = host
                    .viewports
                    .borrow_mut()
                    .window_event(&host.gpu, window_id, &event);
                if let Some(owner) = owner {
                    host.request_viewport_redraw(owner);
                }
            }
            if host.exit_requested {
                self.finish(event_loop);
            }
            return;
        }
        #[cfg(target_os = "android")]
        let Some(event) = host.android_event(event) else {
            return;
        };
        #[cfg(target_arch = "wasm32")]
        let Some(event) = host.browser_input(event) else {
            return;
        };
        // Finish typing for the old owner before routing a new click.
        #[cfg(target_arch = "wasm32")]
        if crate::web::ime::before_pointer(&event) {
            host.frame(&mut self.app);
            self.last_frame = Some(Instant::now());
            if host.exit_requested {
                self.finish(event_loop);
                return;
            }
        }
        if !host.route_pointer(&event) {
            return;
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        if let OsWindowEvent::ModifiersChanged(change) = &event {
            host.modifiers_held = change.state();
        }
        #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
        if host.clipboard_shortcut(&event) {
            host.window.request_redraw();
            return;
        }
        #[cfg(target_os = "windows")]
        track_file_point(&host.ctx, &host.window, &mut host.egui, &event);
        let response = host.egui.on_window_event(&host.window, &event);
        // A requestAnimationFrame is too late for a soft keyboard on iOS.
        // Use this tap's ordinary UI pass to confirm the field and focus
        // it within the pointerup gesture. Avoid a second requested draw.
        #[cfg(target_arch = "wasm32")]
        if crate::web::ime::tap_frame(&event) {
            host.frame(&mut self.app);
            self.last_frame = Some(Instant::now());
            if host.exit_requested {
                self.finish(event_loop);
            }
            return;
        }
        // egui asks to repaint after any event, the redraw itself included;
        // answering that one would draw forever.
        if response.repaint && !matches!(event, OsWindowEvent::RedrawRequested) {
            host.window.request_redraw();
        }
        match event {
            #[cfg(target_os = "windows")]
            OsWindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                windows_icons(&host.window, scale_factor, host.icon_source.as_deref());
            }
            OsWindowEvent::CloseRequested => {
                if self.app.close_requested(host) {
                    self.finish(event_loop);
                    return;
                }
                host.window.request_redraw();
            }
            OsWindowEvent::Resized(size) => host.resize_main(size),
            #[cfg(target_arch = "wasm32")]
            OsWindowEvent::ScaleFactorChanged { .. } => {
                host.resize_main(host.window.inner_size());
            }
            OsWindowEvent::RedrawRequested => {
                host.frame(&mut self.app);
                self.last_frame = Some(Instant::now());
                // Windows for viewports first shown this frame.
                #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
                if host.viewports.borrow_mut().open_wanted(
                    event_loop,
                    &host.ctx,
                    &host.gpu,
                    host.painter.max_texture_side(),
                ) {
                    host.window.request_redraw();
                }
            }
            _ => {}
        }
        if host.exit_requested {
            self.finish(event_loop);
        }
    }
}

// winit 0.30 reports the paths on Windows, but discards OLE's POINTL
// and receives no regular mouse movement during some Explorer drags.
// Sample at the event, before a slow frame can displace the destination.
#[cfg(target_os = "windows")]
fn track_file_point(
    ctx: &egui::Context,
    window: &Window,
    input: &mut egui_winit::State,
    event: &OsWindowEvent,
) {
    if !matches!(
        event,
        OsWindowEvent::HoveredFile(_) | OsWindowEvent::DroppedFile(_)
    ) {
        return;
    }
    if let Some(point) = sue_windows::screen::file_drop_point()
        && let Ok(origin) = window.inner_position()
        && let Some(pos) = file_point_in_window(
            point,
            [origin.x, origin.y],
            egui_winit::pixels_per_point(ctx, window),
        )
    {
        input
            .egui_input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
    }
}

#[cfg(any(target_os = "windows", test))]
fn file_point_in_window(point: [i32; 2], origin: [i32; 2], scale: f32) -> Option<egui::Pos2> {
    if !scale.is_finite() || scale <= 0. {
        return None;
    }
    let axis = |i: usize| point[i].saturating_sub(origin[i]) as f32 / scale;
    Some(egui::pos2(axis(0), axis(1)))
}

/// Runs what Sue asks of the main window. A new size keeps the window on
/// the screen it is on.
fn main_window_commands(window: &Window, ctx: &egui::Context, output: &egui::FullOutput) {
    let Some(root) = output.viewport_output.get(&egui::ViewportId::ROOT) else {
        return;
    };
    let mut info = egui::ViewportInfo::default();
    egui_winit::process_viewport_commands(
        ctx,
        &mut info,
        root.commands.iter().cloned(),
        window,
        &mut Vec::new(),
    );
    let size = root
        .commands
        .iter()
        .rev()
        .find_map(|command| match command {
            egui::ViewportCommand::InnerSize(size) => Some(*size * ctx.pixels_per_point()),
            _ => None,
        });
    // A window that fills its screen stays where it is.
    let Some(size) = size.filter(|_| !window.is_maximized()) else {
        return;
    };
    let (Some(screen), Ok(at)) = (window.current_monitor(), window.outer_position()) else {
        return;
    };
    let (outer, inner) = (window.outer_size(), window.inner_size());
    let frame = [
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    ];
    let (corner, room) = (screen.position(), screen.size());
    let to = winit::dpi::PhysicalPosition::new(
        on_screen(at.x, size.x as i32 + frame[0] as i32, corner.x, room.width),
        on_screen(at.y, size.y as i32 + frame[1] as i32, corner.y, room.height),
    );
    if to != at {
        window.set_outer_position(to);
    }
}

/// Where along one side of a screen, which begins at `from` and is `room`
/// long, a window of `size` at `at` goes to be all on it: a sixteenth away
/// from both ends, where a taskbar may be, or in the middle when it is too
/// large for that.
fn on_screen(at: i32, size: i32, from: i32, room: u32) -> i32 {
    let room = room as i32;
    let edge = room / 16;
    let (low, high) = (from + edge, from + room - edge - size);
    if low <= high {
        at.clamp(low, high)
    } else {
        from + ((room - size) / 2).max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_of_a_new_size_stays_on_its_screen() {
        // Where it was, when it fits there.
        assert_eq!(on_screen(300, 709, 0, 2560), 300);
        // Off the bottom, it goes up; on a second screen, onto that one.
        assert_eq!(on_screen(240, 1260, 0, 1440), 90);
        assert_eq!(on_screen(4300, 531, 2560, 1920), 2560 + 1920 - 120 - 531);
        // Larger than what there is, it begins where the screen does.
        assert_eq!(on_screen(50, 2000, 0, 1440), 0);
    }

    #[test]
    fn mobile_layout_matches_touch_coordinates_at_every_zoom() {
        let bars = SafeAreaInsets {
            top: 24.,
            right: 6.,
            bottom: 34.,
            left: 12.,
        };
        for zoom in [0.675, 0.9, 1., 1.8] {
            for size in [
                egui::vec2(320., 568.),
                egui::vec2(390., 844.),
                egui::vec2(1024., 768.),
            ] {
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size / zoom);
                for (keyboard, bottom) in [(0., 34.), (300., 300.)] {
                    let rect = mobile_rect(screen, bars, keyboard, zoom);
                    assert!((rect.min.to_vec2() * zoom - egui::vec2(12., 24.)).length() < 0.001);
                    let end = size - egui::vec2(6., bottom);
                    assert!((rect.max.to_vec2() * zoom - end).length() < 0.001);
                }
                let covered = mobile_rect(screen, bars, size.y, zoom);
                assert!(covered.height().abs() < f32::EPSILON);
            }
        }
    }

    #[test]
    fn window_and_taskbar_icons_follow_the_monitor_scale() {
        assert_eq!(icon_sizes(1.), [16, 24]);
        assert_eq!(icon_sizes(1.25), [20, 30]);
        assert_eq!(icon_sizes(1.5), [24, 36]);
        assert_eq!(icon_sizes(2.), [32, 48]);
        assert_eq!(icon_sizes(10.), [160, 240]);
        assert_eq!(icon_sizes(f64::NAN), [16, 24]);
    }

    #[test]
    fn file_drop_uses_window_local_points_across_monitors_and_dpi() {
        assert_eq!(
            file_point_in_window([-1130, 326], [-1880, 26], 1.5),
            Some(egui::pos2(500., 200.))
        );
        assert_eq!(
            file_point_in_window([400, -120], [80, -200], 2.),
            Some(egui::pos2(160., 40.))
        );
        assert_eq!(file_point_in_window([0, 0], [0, 0], 0.), None);
    }

    #[test]
    fn the_other_windows_wake_the_loop_in_time() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(40);
        let later = now + Duration::from_millis(400);
        assert_eq!(with_windows(Step::Wait, None), Step::Wait);
        assert_eq!(with_windows(Step::Wait, Some(soon)), Step::WaitUntil(soon));
        assert_eq!(
            with_windows(Step::WaitUntil(later), Some(soon)),
            Step::WaitUntil(soon)
        );
        assert_eq!(
            with_windows(Step::WaitUntil(soon), Some(later)),
            Step::WaitUntil(soon)
        );
        assert_eq!(with_windows(Step::Redraw, Some(soon)), Step::Redraw);
    }

    #[test]
    fn pacing_turns_into_loop_steps() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(40);
        assert_eq!(
            plan_step(FramePacing::Sleep, None, now, None, 60),
            Step::Wait
        );
        assert_eq!(
            plan_step(FramePacing::WakeAt(soon), None, now, None, 60),
            Step::WaitUntil(soon)
        );
        // egui asks for a frame later (a caret blink): wait for it.
        assert_eq!(
            plan_step(FramePacing::Sleep, Some(soon), now, None, 60),
            Step::WaitUntil(soon)
        );
        // egui asks for a frame now (something called request_repaint).
        assert_eq!(
            plan_step(FramePacing::Sleep, Some(now), now, Some(now), 60),
            Step::Redraw
        );
        // Animating at the display rate redraws at once; vsync paces it.
        assert_eq!(
            plan_step(
                FramePacing::Animate { target_hz: 120 },
                None,
                now,
                Some(now),
                120
            ),
            Step::Redraw
        );
        // A 30 FPS cap on a 60 Hz display waits for the next slot.
        assert!(matches!(
            plan_step(
                FramePacing::Animate { target_hz: 30 },
                None,
                now,
                Some(now),
                60
            ),
            Step::WaitUntil(_)
        ));
    }
}

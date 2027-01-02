//! GPU device creation and the window swap chain.

use crate::{GpuTier, GpuVendor, GraphicsApi, HardwareCapabilities, PlatformError};

/// Which GPU draws a window (`display.gpu_preference`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GpuPreference {
    /// The GPU that drives the display, so frames never cross adapters.
    #[default]
    Auto,
    /// The power-saving integrated GPU.
    Integrated,
    /// The high-performance discrete GPU.
    Discrete,
}

impl GpuPreference {
    /// Reads a setting: `integrated`, `discrete`, and anything else is `auto`.
    #[must_use]
    pub fn from_setting(value: &str) -> Self {
        match value {
            "integrated" => Self::Integrated,
            "discrete" => Self::Discrete,
            _ => Self::Auto,
        }
    }

    /// The kind of adapter this preference asks for, if any.
    #[must_use]
    pub fn device_type(self) -> Option<wgpu::DeviceType> {
        match self {
            Self::Auto => None,
            Self::Integrated => Some(wgpu::DeviceType::IntegratedGpu),
            Self::Discrete => Some(wgpu::DeviceType::DiscreteGpu),
        }
    }
}

/// `integrated`, `discrete`, `virtual`, `software` or `other`, as the
/// settings name kinds of adapter.
#[must_use]
pub fn device_kind(device_type: wgpu::DeviceType) -> &'static str {
    match device_type {
        wgpu::DeviceType::IntegratedGpu => "integrated",
        wgpu::DeviceType::DiscreteGpu => "discrete",
        wgpu::DeviceType::VirtualGpu => "virtual",
        wgpu::DeviceType::Cpu => "software",
        wgpu::DeviceType::Other => "other",
    }
}

/// `NVIDIA GeForce RTX 5070 (discrete GPU, Dx12)`.
fn describe(info: &wgpu::AdapterInfo) -> String {
    format!(
        "{} ({} GPU, {:?})",
        info.name,
        device_kind(info.device_type),
        info.backend
    )
}

/// How much a backend is preferred for the same GPU (lower first): the
/// system's native API, then Vulkan, then the rest.
fn backend_rank(backend: wgpu::Backend) -> u8 {
    match backend {
        wgpu::Backend::Dx12 if cfg!(windows) => 0,
        wgpu::Backend::Metal => 0,
        wgpu::Backend::Vulkan => 1,
        wgpu::Backend::Gl => 3,
        _ => 2,
    }
}

/// The GPU objects every renderer needs.
pub struct GpuContext {
    /// The wgpu instance.
    pub instance: wgpu::Instance,
    /// The chosen adapter.
    pub adapter: wgpu::Adapter,
    /// The logical device.
    pub device: wgpu::Device,
    /// The submission queue.
    pub queue: wgpu::Queue,
    /// Every GPU this machine offers, as `describe` labels them.
    available: Vec<String>,
}

impl std::fmt::Debug for GpuContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let info = self.adapter.get_info();
        f.debug_struct("GpuContext")
            .field("adapter", &info.name)
            .field("backend", &info.backend)
            .finish_non_exhaustive()
    }
}

// On 32-bit Windows the Vulkan debug callback can abort before we have
// an adapter, and DX12 can fail while creating the first egui pipeline.
// Apply this before instance creation, including for offscreen rendering.
// Keep an explicit WGPU_BACKEND selection for diagnostics.
pub(crate) fn configure_backends(descriptor: &mut wgpu::InstanceDescriptor) {
    if cfg!(all(windows, target_arch = "x86")) && std::env::var_os("WGPU_BACKEND").is_none() {
        descriptor.backends = wgpu::Backends::GL;
    }
}

pub(crate) fn headless_descriptor() -> wgpu::InstanceDescriptor {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    configure_backends(&mut descriptor);
    descriptor
}

impl GpuContext {
    /// A device for offscreen rendering (snapshots, tests). Tries a hardware
    /// adapter first, then the software fallback adapter.
    ///
    /// # Errors
    /// [`PlatformError::Gpu`] if no adapter or device is available.
    pub fn headless() -> Result<Self, PlatformError> {
        let instance = wgpu::Instance::new(headless_descriptor());
        // Offscreen frames are never shown, so the power-saving GPU is enough.
        pollster::block_on(Self::with_instance(
            instance,
            None,
            GpuPreference::Integrated,
        ))
    }

    /// [`Self::headless`] on the kind of GPU `preference` asks for, so a
    /// benchmark can compare the integrated GPU with the discrete one.
    ///
    /// # Errors
    /// [`PlatformError::Gpu`] if no adapter or device is available.
    pub fn headless_on(preference: GpuPreference) -> Result<Self, PlatformError> {
        let instance = wgpu::Instance::new(headless_descriptor());
        pollster::block_on(Self::with_instance(instance, None, preference))
    }

    /// A headless device on the adapter the desktop window would take
    /// with `preference`: the same choice ([`Self::with_instance`], every
    /// backend `WGPU_BACKEND` allows), only with no window to draw into.
    /// `SUE_GPU` (`auto`, `integrated`, `discrete`) overrides
    /// `preference`, as for the tests.
    ///
    /// # Errors
    /// [`PlatformError::Gpu`] if no adapter or device is available.
    pub fn headless_as_window(preference: GpuPreference) -> Result<Self, PlatformError> {
        let preference = match std::env::var("SUE_GPU").as_deref() {
            Ok(value) if !value.is_empty() => GpuPreference::from_setting(value),
            _ => preference,
        };
        let instance = wgpu::Instance::new(headless_descriptor());
        pollster::block_on(Self::with_instance(instance, None, preference))
    }

    /// The headless device GPU tests run on: [`Self::headless`], or the
    /// kind of GPU `SUE_GPU` names (`integrated`, `discrete` or the
    /// system's `software` one), so the same tests can be run on every
    /// GPU of a machine (with `WGPU_BACKEND` choosing its API).
    ///
    /// # Errors
    /// [`PlatformError::Gpu`] if no adapter or device is available, or
    /// only one Sue never shows a picture on ([`crate::canvas_suits`]).
    pub fn headless_for_tests() -> Result<Self, PlatformError> {
        let gpu = match std::env::var("SUE_GPU").as_deref() {
            Ok("discrete") => Self::headless_on(GpuPreference::Discrete),
            Ok("integrated") => Self::headless_on(GpuPreference::Integrated),
            Ok("software") => pollster::block_on(Self::software()),
            _ => Self::headless(),
        }?;
        if crate::paint::canvas_suits(&gpu.adapter.get_info()) {
            Ok(gpu)
        } else {
            Err(PlatformError::Gpu(format!(
                "no pictures are shown on {}",
                gpu.adapter_label()
            )))
        }
    }

    /// [`Self::headless_for_tests`] for tests that draw a lot, which take
    /// many minutes on a GPU the system draws itself: that one only when
    /// `SUE_GPU` asks for it.
    ///
    /// # Errors
    /// As [`Self::headless_for_tests`], or only a slow GPU.
    pub fn quick_for_tests() -> Result<Self, PlatformError> {
        let gpu = Self::headless_for_tests()?;
        if gpu.is_drawn_by_system() && std::env::var("SUE_GPU").as_deref() != Ok("software") {
            return Err(PlatformError::Gpu(format!(
                "too slow for this test: {}",
                gpu.adapter_label()
            )));
        }
        Ok(gpu)
    }

    /// Whether the GPU is one the system draws on the processor.
    #[must_use]
    pub fn is_drawn_by_system(&self) -> bool {
        self.adapter.get_info().device_type == wgpu::DeviceType::Cpu
    }

    /// The GPU the system draws itself, as on a machine that has none.
    async fn software() -> Result<Self, PlatformError> {
        let instance = wgpu::Instance::new(headless_descriptor());
        let options = wgpu::RequestAdapterOptions {
            force_fallback_adapter: true,
            ..Default::default()
        };
        let adapter = instance.request_adapter(&options).await;
        let adapter = adapter.map_err(|error| PlatformError::Gpu(error.to_string()))?;
        Self::opened(instance, adapter, Vec::new()).await
    }

    /// Picks an adapter compatible with `surface` (if any) by `preference`
    /// and opens a device.
    pub(crate) async fn with_instance(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        preference: GpuPreference,
    ) -> Result<Self, PlatformError> {
        let adapters = instance.enumerate_adapters(wgpu::Backends::all()).await;
        let mut available: Vec<String> = Vec::new();
        for adapter in &adapters {
            let info = adapter.get_info();
            // Real chips only: not software rasterizers, and not the same
            // chip again under an OpenGL driver's longer name.
            if matches!(
                info.device_type,
                wgpu::DeviceType::Cpu | wgpu::DeviceType::Other
            ) {
                continue;
            }
            let label = format!("{} ({} GPU)", info.name, device_kind(info.device_type));
            if !available.contains(&label) {
                available.push(label);
            }
        }
        let mut adapter = match preference.device_type() {
            None => display_adapter(adapters, surface),
            // Exactly the kind of GPU asked for, through its best backend.
            Some(wanted) => adapters
                .into_iter()
                .filter(|adapter| {
                    adapter.get_info().device_type == wanted
                        && surface.is_none_or(|target| adapter.is_surface_supported(target))
                })
                .min_by_key(|adapter| backend_rank(adapter.get_info().backend)),
        };
        let power_preference = match preference {
            GpuPreference::Discrete => wgpu::PowerPreference::HighPerformance,
            GpuPreference::Integrated => wgpu::PowerPreference::LowPower,
            // Windows lists the display GPU first; elsewhere the integrated
            // GPU usually drives the display.
            GpuPreference::Auto if cfg!(windows) => wgpu::PowerPreference::None,
            GpuPreference::Auto => wgpu::PowerPreference::LowPower,
        };
        for force_fallback_adapter in [false, true] {
            if adapter.is_some() {
                break;
            }
            let options = wgpu::RequestAdapterOptions {
                power_preference,
                force_fallback_adapter,
                compatible_surface: surface,
                ..Default::default()
            };
            adapter = instance.request_adapter(&options).await.ok();
        }
        let adapter =
            adapter.ok_or_else(|| PlatformError::Gpu("no compatible GPU adapter".to_owned()))?;
        Self::opened(instance, adapter, available).await
    }

    /// Opens a device on `adapter`.
    async fn opened(
        instance: wgpu::Instance,
        adapter: wgpu::Adapter,
        available: Vec<String>,
    ) -> Result<Self, PlatformError> {
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("sue"),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|error| PlatformError::Gpu(error.to_string()))?;
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            available,
        })
    }

    /// `name (kind GPU, backend)` of the adapter, for diagnostics.
    #[must_use]
    pub fn adapter_label(&self) -> String {
        describe(&self.adapter.get_info())
    }

    /// The kind of GPU drawing: `integrated`, `discrete` and so on.
    #[must_use]
    pub fn adapter_kind(&self) -> &'static str {
        device_kind(self.adapter.get_info().device_type)
    }

    /// Every GPU this machine offers, e.g. `AMD Radeon(TM) Graphics
    /// (integrated GPU)`.
    #[must_use]
    pub fn available(&self) -> &[String] {
        &self.available
    }

    /// `base` with the graphics API, vendor and tier filled in from the adapter.
    #[must_use]
    pub fn describe(&self, base: HardwareCapabilities) -> HardwareCapabilities {
        describe_adapter(&self.adapter.get_info(), base)
    }
}

/// The adapter for the GPU that drives the primary display, on Windows.
///
/// DXGI lists that GPU first, after applying the per-app choice in the system
/// graphics settings. Drawing on any other GPU makes Windows copy every frame
/// across adapters, and that copy keeps a time-critical driver thread busy
/// even while the window sleeps (measured: a full core, with the integrated
/// GPU drawing for a monitor on the discrete one).
fn display_adapter(
    adapters: Vec<wgpu::Adapter>,
    surface: Option<&wgpu::Surface<'_>>,
) -> Option<wgpu::Adapter> {
    if !cfg!(windows) {
        return None;
    }
    let display = adapters
        .iter()
        .find(|adapter| adapter.get_info().backend == wgpu::Backend::Dx12)?
        .get_info();
    // The same GPU through the first backend wgpu itself would choose.
    adapters.into_iter().find(|adapter| {
        let info = adapter.get_info();
        info.vendor == display.vendor
            && info.device == display.device
            && info.device_type != wgpu::DeviceType::Cpu
            && surface.is_none_or(|target| adapter.is_surface_supported(target))
    })
}

/// Fills GPU facts into `base` from adapter information.
#[must_use]
pub fn describe_adapter(
    info: &wgpu::AdapterInfo,
    base: HardwareCapabilities,
) -> HardwareCapabilities {
    let graphics_api = match info.backend {
        wgpu::Backend::Vulkan => GraphicsApi::Vulkan,
        wgpu::Backend::Dx12 => GraphicsApi::Dx12,
        wgpu::Backend::Metal => GraphicsApi::Metal,
        // In the browser, wgpu's GL is WebGL2, which is OpenGL ES 3.
        wgpu::Backend::Gl if cfg!(target_arch = "wasm32") => GraphicsApi::Gles,
        wgpu::Backend::Gl => GraphicsApi::OpenGl,
        wgpu::Backend::BrowserWebGpu => GraphicsApi::WebGpu,
        _ => GraphicsApi::None,
    };
    let gpu_vendor = match info.vendor {
        0x10DE => GpuVendor::Nvidia,
        0x1002 | 0x1022 => GpuVendor::Amd,
        0x8086 => GpuVendor::Intel,
        0x106B => GpuVendor::Apple,
        0x5143 => GpuVendor::Qualcomm,
        0x13B5 => GpuVendor::Arm,
        0 => GpuVendor::Unknown,
        _ => GpuVendor::Other,
    };
    let tier = match info.device_type {
        wgpu::DeviceType::DiscreteGpu => GpuTier::HighEnd,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::VirtualGpu => GpuTier::Mainstream,
        wgpu::DeviceType::Cpu => GpuTier::Software,
        wgpu::DeviceType::Other => GpuTier::Unknown,
    };
    // A GL-only driver is treated as legacy hardware, however fast the chip.
    let gpu_tier = if matches!(graphics_api, GraphicsApi::OpenGl | GraphicsApi::Gles) {
        tier.min(GpuTier::Legacy)
    } else {
        tier
    };
    HardwareCapabilities {
        graphics_api,
        gpu_vendor,
        gpu_tier,
        ..base
    }
}

/// The size a surface of size `drawn` has to take for a window of size
/// `window`; `None` when it has it, or the window has none (minimized).
#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
fn outgrown(drawn: [u32; 2], window: [u32; 2]) -> Option<[u32; 2]> {
    (window != drawn && !window.contains(&0)).then_some(window)
}

/// The swap chain of a window.
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl WindowSurface {
    pub(crate) fn new(
        surface: wgpu::Surface<'static>,
        gpu: &GpuContext,
        width: u32,
        height: u32,
    ) -> Result<Self, PlatformError> {
        let mut config = surface
            .get_default_config(&gpu.adapter, width.max(1), height.max(1))
            .ok_or_else(|| {
                PlatformError::Gpu("the surface is not supported by the adapter".to_owned())
            })?;
        let capabilities = surface.get_capabilities(&gpu.adapter);
        if let Some(format) = capabilities
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::is_srgb)
        {
            config.format = format;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 2;
        surface.configure(&gpu.device, &config);
        Ok(Self { surface, config })
    }

    /// The swap-chain texture format.
    #[must_use]
    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// Current size in physical pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub(crate) fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Follows the size its window has now; `true` when that was another.
    /// Call it before a frame: a window that Sue resizes itself (a dialog
    /// that grows to fit what it holds) has its new size at once under
    /// Wayland, and no `Resized` comes for it. Drawn at the old size, the
    /// desktop would stretch the picture over the new one.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    pub(crate) fn follow(&mut self, gpu: &GpuContext, window: [u32; 2]) -> bool {
        let Some([width, height]) = outgrown([self.config.width, self.config.height], window)
        else {
            return false;
        };
        self.resize(gpu, width, height);
        true
    }

    /// The next frame to draw into, or `None` to skip this frame (the window is
    /// minimized, occluded, or the surface had to be reconfigured).
    pub(crate) fn acquire(&mut self, gpu: &GpuContext) -> Option<wgpu::SurfaceTexture> {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => Some(frame),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                drop(frame);
                self.surface.configure(&gpu.device, &self.config);
                None
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(
        backend: wgpu::Backend,
        vendor: u32,
        device_type: wgpu::DeviceType,
    ) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "test".to_owned(),
            vendor,
            device: 0,
            device_type,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend,
            subgroup_min_size: 4,
            subgroup_max_size: 128,
            transient_saves_memory: None,
            limit_bucket: None,
        }
    }

    #[test]
    fn rendering_backend_respects_the_host_and_explicit_overrides() {
        let configured = headless_descriptor();
        let initial = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
        if cfg!(all(windows, target_arch = "x86")) && std::env::var_os("WGPU_BACKEND").is_none() {
            assert_eq!(configured.backends, wgpu::Backends::GL);
        } else {
            assert_eq!(configured.backends, initial.backends);
        }
    }

    #[test]
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    fn a_surface_follows_a_window_resized_without_an_event() {
        // The New dialog under Wayland: asked for taller, it is at once.
        assert_eq!(outgrown([562, 300], [562, 446]), Some([562, 446]));
        assert_eq!(outgrown([562, 446], [562, 446]), None);
        assert_eq!(outgrown([562, 446], [0, 0]), None, "minimized");
        assert_eq!(outgrown([562, 446], [562, 0]), None);
    }

    #[test]
    fn gpu_preference_reads_its_setting() {
        assert_eq!(
            GpuPreference::from_setting("integrated"),
            GpuPreference::Integrated
        );
        assert_eq!(
            GpuPreference::from_setting("discrete"),
            GpuPreference::Discrete
        );
        assert_eq!(GpuPreference::from_setting("auto"), GpuPreference::Auto);
        assert_eq!(GpuPreference::from_setting("bogus"), GpuPreference::Auto);
        assert_eq!(
            GpuPreference::Integrated.device_type(),
            Some(wgpu::DeviceType::IntegratedGpu)
        );
        assert_eq!(GpuPreference::Auto.device_type(), None);
        assert_eq!(device_kind(wgpu::DeviceType::DiscreteGpu), "discrete");
    }

    #[test]
    #[ignore = "needs a real GPU; run with --ignored --nocapture"]
    fn each_preference_draws_on_that_kind_of_gpu() {
        for preference in [GpuPreference::Integrated, GpuPreference::Discrete] {
            let instance = wgpu::Instance::new(headless_descriptor());
            let gpu =
                pollster::block_on(GpuContext::with_instance(instance, None, preference)).unwrap();
            println!("{preference:?} draws on {}", gpu.adapter_label());
            let wanted = preference.device_type().unwrap();
            let offered = gpu
                .available()
                .iter()
                .any(|label| label.contains(&format!("({} GPU)", device_kind(wanted))));
            if offered {
                assert_eq!(gpu.adapter.get_info().device_type, wanted);
            }
        }
    }

    #[test]
    #[ignore = "needs a real GPU; run with --ignored --nocapture"]
    fn auto_draws_on_the_display_gpu() {
        let instance = wgpu::Instance::new(headless_descriptor());
        let gpu = pollster::block_on(GpuContext::with_instance(
            instance,
            None,
            GpuPreference::Auto,
        ))
        .unwrap();
        println!("auto draws on {}", gpu.adapter_label());
        if cfg!(windows)
            && headless_descriptor()
                .backends
                .contains(wgpu::Backends::DX12)
        {
            let display = pollster::block_on(gpu.instance.enumerate_adapters(wgpu::Backends::DX12))
                .into_iter()
                .next()
                .unwrap()
                .get_info();
            let chosen = gpu.adapter.get_info();
            assert_eq!(
                (chosen.vendor, chosen.device),
                (display.vendor, display.device)
            );
        }
    }

    #[test]
    fn adapters_map_to_capabilities() {
        let base = HardwareCapabilities::probe_portable();
        let discrete = describe_adapter(
            &info(wgpu::Backend::Vulkan, 0x10DE, wgpu::DeviceType::DiscreteGpu),
            base.clone(),
        );
        assert_eq!(
            (
                discrete.graphics_api,
                discrete.gpu_vendor,
                discrete.gpu_tier
            ),
            (GraphicsApi::Vulkan, GpuVendor::Nvidia, GpuTier::HighEnd)
        );
        let gl = describe_adapter(
            &info(wgpu::Backend::Gl, 0x8086, wgpu::DeviceType::IntegratedGpu),
            base.clone(),
        );
        assert_eq!(
            (gl.graphics_api, gl.gpu_tier),
            (GraphicsApi::OpenGl, GpuTier::Legacy)
        );
        let software = describe_adapter(
            &info(wgpu::Backend::Dx12, 0x1414, wgpu::DeviceType::Cpu),
            base,
        );
        assert_eq!(
            (software.gpu_vendor, software.gpu_tier),
            (GpuVendor::Other, GpuTier::Software)
        );
    }
}

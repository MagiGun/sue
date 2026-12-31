//! Operating system, form factor and hardware capability descriptions.

use std::fmt;

/// The operating system family Sue is running on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OsFamily {
    /// Microsoft Windows.
    Windows,
    /// Linux and other freedesktop systems.
    Linux,
    /// Apple macOS.
    MacOs,
    /// Google Android.
    Android,
    /// Apple iOS / iPadOS.
    Ios,
    /// A web browser (Sue built to WebAssembly).
    Web,
    /// Anything else (BSDs, …); treated like Linux for paths.
    Other,
}

impl OsFamily {
    /// The family this binary was compiled for.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "android") {
            Self::Android
        } else if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "ios") {
            Self::Ios
        } else if cfg!(target_arch = "wasm32") {
            Self::Web
        } else {
            Self::Other
        }
    }

    /// Consume one system Back intent per input batch, including when
    /// a held key repeats. A browser navigation key on other systems
    /// always remains available to the app. Winit maps Android's Back
    /// to BrowserBack, which egui-winit already delivers to us.
    #[must_use]
    pub fn take_system_back(self, ctx: &egui::Context) -> bool {
        if self != Self::Android {
            return false;
        }
        ctx.input_mut(|input| {
            let mut back = false;
            input.events.retain(|event| {
                if let egui::Event::Key {
                    key: egui::Key::BrowserBack,
                    pressed,
                    repeat,
                    ..
                } = event
                {
                    back |= *pressed && !*repeat;
                    false
                } else {
                    true
                }
            });
            if back {
                // Some hardware offers Escape as well. Only the owner
                // chosen by the shell may receive a dismissal.
                input.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            ..
                        }
                    )
                });
            }
            back && input.focused
        })
    }

    /// `true` for Android and iOS.
    #[must_use]
    pub const fn is_mobile(self) -> bool {
        matches!(self, Self::Android | Self::Ios)
    }

    /// Display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Windows => "Windows",
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Android => "Android",
            Self::Ios => "iOS",
            Self::Web => "Web",
            Self::Other => "Other",
        }
    }
}

impl fmt::Display for OsFamily {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The physical shape of the device, which selects the layout topology.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FormFactor {
    /// Mouse, keyboard and a large screen.
    Desktop,
    /// Large touch screen, often with a stylus.
    Tablet,
    /// Phone: small touch screen, thumb reach.
    Mobile,
}

impl FormFactor {
    /// Smallest screen side, in density-independent pixels, from which a mobile
    /// device counts as a tablet (Android's `sw600dp` convention).
    pub const TABLET_MIN_SMALLEST_SIDE_DP: f32 = 600.0;

    /// Classifies a device from its OS and the smallest side of its screen.
    #[must_use]
    pub fn classify(os: OsFamily, smallest_side_dp: f32) -> Self {
        if !os.is_mobile() {
            Self::Desktop
        } else if smallest_side_dp >= Self::TABLET_MIN_SMALLEST_SIDE_DP {
            Self::Tablet
        } else {
            Self::Mobile
        }
    }

    /// The layout for a page in a browser.
    ///
    /// A browser without touch as its main input is a desktop. A touch
    /// screen is a tablet from [`Self::TABLET_MIN_SMALLEST_SIDE_DP`] up,
    /// whatever its browser says it is: tablets ask for desktop sites by
    /// default (an iPad's Safari says it is a Mac). A smaller touch screen
    /// is a phone, unless its browser was told to show the desktop site
    /// (Request Desktop Site), which shows in a user agent `mobile_agent`
    /// is `false` for.
    #[must_use]
    pub fn for_browser(touch: bool, mobile_agent: bool, smallest_side_dp: f32) -> Self {
        if !touch {
            Self::Desktop
        } else if smallest_side_dp >= Self::TABLET_MIN_SMALLEST_SIDE_DP {
            Self::Tablet
        } else if mobile_agent {
            Self::Mobile
        } else {
            Self::Desktop
        }
    }

    /// A canvas can still have its 300 by 150 backing buffer when winit
    /// opens it. Use its CSS box for split views. Limit the result to the
    /// real screen for phones requesting a wider desktop site. Neither
    /// measurement depends on the initial interface zoom.
    #[cfg(any(test, target_arch = "wasm32"))]
    pub(crate) fn for_page(
        touch: bool,
        mobile_agent: bool,
        screen: Option<f32>,
        canvas: Option<f32>,
        surface: f32,
    ) -> Self {
        let valid = |side: &f32| side.is_finite() && *side > 0.;
        let screen = screen.filter(valid);
        let page = canvas.filter(valid).or(screen).unwrap_or(surface);
        Self::for_browser(
            touch,
            mobile_agent,
            screen.map_or(page, |side| side.min(page)),
        )
    }

    /// `true` when a browser's user agent says it is on a phone or tablet
    /// (Android, iPhone, iPad, or a "Mobile" browser). A phone's browser
    /// asked for the desktop site says it is a computer instead.
    #[must_use]
    pub fn mobile_agent(user_agent: &str) -> bool {
        ["Mobi", "Android", "iPhone", "iPad", "iPod"]
            .iter()
            .any(|token| user_agent.contains(token))
    }

    /// The layout people chose in Settings (`display.interface`):
    /// `desktop`, `tablet` or `phone`, or this device's own for `auto`
    /// and anything else.
    #[must_use]
    pub fn chosen(self, interface: &str) -> Self {
        match interface {
            "desktop" => Self::Desktop,
            "tablet" => Self::Tablet,
            "phone" => Self::Mobile,
            _ => self,
        }
    }

    /// `true` for the touch layouts (tablets and phones).
    #[must_use]
    pub const fn is_touch(self) -> bool {
        matches!(self, Self::Tablet | Self::Mobile)
    }

    /// Display name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Tablet => "Tablet",
            Self::Mobile => "Mobile",
        }
    }
}

impl fmt::Display for FormFactor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The graphics API the renderer can target.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphicsApi {
    /// No GPU surface (headless or software only).
    None,
    /// Desktop OpenGL.
    OpenGl,
    /// OpenGL ES.
    Gles,
    /// Vulkan.
    Vulkan,
    /// Direct3D 12.
    Dx12,
    /// Apple Metal.
    Metal,
    /// The browser's WebGPU.
    WebGpu,
}

/// Coarse GPU performance class.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GpuTier {
    /// Not probed.
    Unknown,
    /// CPU rasterizer.
    Software,
    /// Old or very low-power GPU: fixed-function-era features only.
    Legacy,
    /// Typical integrated or entry discrete GPU.
    Mainstream,
    /// Recent discrete or high-end mobile GPU.
    HighEnd,
}

/// GPU vendor, used to gate vendor-specific compute backends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuVendor {
    /// Not probed.
    Unknown,
    /// NVIDIA.
    Nvidia,
    /// AMD.
    Amd,
    /// Intel.
    Intel,
    /// Apple.
    Apple,
    /// Qualcomm.
    Qualcomm,
    /// Arm (Mali).
    Arm,
    /// Any other vendor.
    Other,
}

/// Where the device draws power from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PowerSource {
    /// Not probed.
    Unknown,
    /// Wall power.
    Mains,
    /// Battery, optionally with the OS low-power mode enabled.
    Battery {
        /// `true` when the OS battery saver is on.
        low_power_mode: bool,
    },
}

impl PowerSource {
    /// `true` when the OS battery saver is on.
    #[must_use]
    pub const fn is_low_power(self) -> bool {
        matches!(
            self,
            Self::Battery {
                low_power_mode: true
            }
        )
    }
}

/// What the hardware can do. Hosts fill in what they can probe; the rest stays
/// at the conservative defaults of [`HardwareCapabilities::probe_portable`].
#[derive(Clone, Debug, PartialEq)]
pub struct HardwareCapabilities {
    /// Logical CPU cores.
    pub logical_cores: usize,
    /// Display refresh rate in Hz.
    pub display_refresh_hz: u32,
    /// Graphics API available to the renderer.
    pub graphics_api: GraphicsApi,
    /// GPU performance class.
    pub gpu_tier: GpuTier,
    /// GPU vendor.
    pub gpu_vendor: GpuVendor,
    /// Physical memory in bytes, if known.
    pub memory_bytes: Option<u64>,
    /// Power source.
    pub power: PowerSource,
    /// A touch screen is present.
    pub touch: bool,
    /// A pressure-sensitive stylus is present.
    pub stylus: bool,
}

impl HardwareCapabilities {
    /// Fallback refresh rate when the display cannot be queried.
    pub const DEFAULT_REFRESH_HZ: u32 = 60;

    /// Capabilities discoverable through the portable standard library alone:
    /// the core count. Everything else is reported as unknown.
    #[must_use]
    pub fn probe_portable() -> Self {
        // std knows no core count in the browser; the page does.
        #[cfg(target_arch = "wasm32")]
        let logical_cores = crate::web::page::logical_cores();
        #[cfg(not(target_arch = "wasm32"))]
        let logical_cores = sue_core::cores();
        Self {
            logical_cores,
            display_refresh_hz: Self::DEFAULT_REFRESH_HZ,
            graphics_api: GraphicsApi::None,
            gpu_tier: GpuTier::Unknown,
            gpu_vendor: GpuVendor::Unknown,
            memory_bytes: None,
            power: PowerSource::Unknown,
            touch: false,
            stylus: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_back_is_one_press_and_never_steals_a_desktop_key() {
        use egui::{Event, Key, Modifiers};

        let ctx = egui::Context::default();
        let key = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let check = |events, pressed| {
            ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    let ctx = ui.ctx();
                    assert!(!OsFamily::Web.take_system_back(ctx));
                    assert!(!OsFamily::Windows.take_system_back(ctx));
                    assert_eq!(OsFamily::Android.take_system_back(ctx), pressed);
                    assert!(!OsFamily::Android.take_system_back(ctx));
                    assert!(!ui.input(|i| i.key_pressed(Key::BrowserBack)));
                    assert!(!ui.input(|i| i.key_pressed(Key::Escape)));
                },
            )
            .drop_without_applying_deltas();
        };
        check(
            vec![key(Key::BrowserBack, true), key(Key::Escape, true)],
            true,
        );
        check(vec![key(Key::BrowserBack, true)], false);
        check(
            vec![key(Key::BrowserBack, false), key(Key::Escape, false)],
            false,
        );
        check(
            vec![
                key(Key::BrowserBack, true),
                key(Key::BrowserBack, false),
                key(Key::BrowserBack, true),
                key(Key::BrowserBack, false),
            ],
            true,
        );
    }

    #[test]
    fn people_can_choose_another_layout_than_their_devices() {
        assert_eq!(FormFactor::Mobile.chosen("desktop"), FormFactor::Desktop);
        assert_eq!(FormFactor::Desktop.chosen("phone"), FormFactor::Mobile);
        assert_eq!(FormFactor::Tablet.chosen("auto"), FormFactor::Tablet);
        assert_eq!(FormFactor::Mobile.chosen("nonsense"), FormFactor::Mobile);
        assert!(FormFactor::Tablet.is_touch() && !FormFactor::Desktop.is_touch());
    }

    #[test]
    fn a_browser_shows_the_desktop_site_when_asked() {
        let phone = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36                      (KHTML, like Gecko) Chrome/130.0 Mobile Safari/537.36";
        let iphone = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)                       AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0                       Mobile/15E148 Safari/604.1";
        // Request Desktop Site: Chrome on Android says Linux, Safari on
        // an iPhone or iPad says Mac.
        let android_desktop = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36                                (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
        let mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)                    AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
        assert!(FormFactor::mobile_agent(phone) && FormFactor::mobile_agent(iphone));
        assert!(!FormFactor::mobile_agent(android_desktop) && !FormFactor::mobile_agent(mac));

        let layout = |agent: &str, touch: bool, side: f32| {
            FormFactor::for_browser(touch, FormFactor::mobile_agent(agent), side)
        };
        assert_eq!(layout(phone, true, 412.0), FormFactor::Mobile);
        assert_eq!(layout(iphone, true, 390.0), FormFactor::Mobile);
        assert_eq!(layout(android_desktop, true, 412.0), FormFactor::Desktop);
        assert_eq!(layout(mac, true, 390.0), FormFactor::Desktop);
        // A tablet stays a tablet: an iPad's Safari always says Mac.
        assert_eq!(layout(mac, true, 820.0), FormFactor::Tablet);
        assert_eq!(layout(android_desktop, true, 800.0), FormFactor::Tablet);
        // A computer, touch screen or not, with a mouse.
        assert_eq!(layout(mac, false, 900.0), FormFactor::Desktop);
        assert_eq!(layout(phone, false, 412.0), FormFactor::Desktop);
    }

    #[test]
    fn browser_layout_uses_the_css_size_before_the_surface_resizes() {
        use FormFactor::{Desktop, Mobile, Tablet};
        let for_page = FormFactor::for_page;
        for surface in [0., 1., 150., 768., 1536.] {
            assert_eq!(
                for_page(true, true, Some(768.), Some(768.), surface),
                Tablet
            );
            assert_eq!(
                for_page(true, false, Some(820.), Some(600.), surface),
                Tablet
            );
            assert_eq!(
                for_page(true, true, Some(768.), Some(412.), surface),
                Mobile
            );
            assert_eq!(for_page(true, true, None, Some(768.), surface), Tablet);
            assert_eq!(for_page(true, true, Some(768.), Some(0.), surface), Tablet);
            assert_eq!(
                for_page(true, false, Some(390.), Some(980.), surface),
                Desktop
            );
            assert_eq!(
                for_page(false, true, Some(768.), Some(768.), surface),
                Desktop
            );
        }
        assert_eq!(for_page(true, true, None, None, 768.), Tablet);
        assert_eq!(for_page(true, true, None, None, 390.), Mobile);
    }

    #[test]
    fn classifies_form_factors() {
        assert_eq!(
            FormFactor::classify(OsFamily::Windows, 300.0),
            FormFactor::Desktop
        );
        assert_eq!(
            FormFactor::classify(OsFamily::Android, 411.0),
            FormFactor::Mobile
        );
        assert_eq!(
            FormFactor::classify(OsFamily::Ios, 820.0),
            FormFactor::Tablet
        );
        assert_eq!(
            FormFactor::classify(OsFamily::Android, 600.0),
            FormFactor::Tablet
        );
    }

    #[test]
    fn current_os_matches_target() {
        let os = OsFamily::current();
        assert_eq!(os == OsFamily::Windows, cfg!(target_os = "windows"));
        assert!(!os.name().is_empty());
    }

    #[test]
    fn portable_probe_is_conservative() {
        let caps = HardwareCapabilities::probe_portable();
        assert!(caps.logical_cores >= 1);
        assert_eq!(caps.gpu_tier, GpuTier::Unknown);
        assert!(!caps.power.is_low_power());
        assert!(
            PowerSource::Battery {
                low_power_mode: true
            }
            .is_low_power()
        );
    }
}

/// The physical memory of this computer in bytes, where the system says:
/// Windows through `GlobalMemoryStatusEx`, Linux and Android from
/// `/proc/meminfo`; `None` elsewhere (macOS, iOS, the browser).
#[must_use]
pub fn system_memory() -> Option<u64> {
    #[cfg(target_os = "windows")]
    {
        sue_windows::memory::system_memory()
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        meminfo_total(&text)
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "android")))]
    {
        None
    }
}

/// The memory, in bytes, that everything which can be undone may take: a
/// third of the computer's, at least 1 GiB; 2 GiB where it is not known,
/// and 512 MiB in a browser, which gives a page 4 GiB in all.
#[must_use]
pub fn undo_memory() -> usize {
    if cfg!(target_family = "wasm") {
        return 512 << 20;
    }
    let bytes = system_memory().map_or(2 << 30, |all| (all / 3).max(1 << 30));
    usize::try_from(bytes).unwrap_or(1 << 30)
}

/// `MemTotal` of a `/proc/meminfo` text, in bytes.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android", test)),
    allow(dead_code)
)]
fn meminfo_total(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(test)]
mod memory_tests {
    #[test]
    fn meminfo_gives_the_total_in_bytes() {
        let text = "MemTotal:       16303272 kB\nMemFree:          123456 kB\n";
        assert_eq!(super::meminfo_total(text), Some(16_303_272 * 1024));
        assert_eq!(super::meminfo_total("MemFree: 1 kB\n"), None);
    }

    #[test]
    fn this_computer_says_its_memory() {
        if cfg!(any(target_os = "windows", target_os = "linux")) {
            assert!(super::system_memory().is_some_and(|bytes| bytes >= 1 << 30));
        }
    }
}

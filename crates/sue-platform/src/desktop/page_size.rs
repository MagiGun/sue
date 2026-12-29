//! Keep the swap chain, the visible page and the pointer coordinate
//! system together even when the observer reports CSS pixels as device
//! pixels. The drawing buffer may also still have its HTML default size.

use winit::dpi::PhysicalSize;

/// Derive the surface density once, when the window or device changes.
/// Keep native rounding when the reported dimensions agree to a pixel.
pub(super) fn resolve(
    observed: PhysicalSize<u32>,
    css: Option<[u32; 2]>,
    density: f32,
    texture_limit: u32,
) -> (PhysicalSize<u32>, f32) {
    let density = if density.is_finite() && density > 0. {
        density
    } else {
        1.
    };
    let Some([width, height]) = css.filter(|[w, h]| *w != 0 && *h != 0) else {
        return (observed, density);
    };
    let limit = texture_limit.max(1);
    let scale = density.min(limit as f32 / width.max(height) as f32);
    let pixels = |side: u32, measured: u32| {
        let expected = side as f32 * scale;
        if (1..=limit).contains(&measured) && (measured as f32 - expected).abs() < 1. {
            measured
        } else {
            (expected.round() as u32).clamp(1, limit)
        }
    };
    (
        PhysicalSize::new(
            pixels(width, observed.width),
            pixels(height, observed.height),
        ),
        scale,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_the_visible_page_at_device_density() {
        let tablet = PhysicalSize::new(1152, 1536);
        for initial in [
            PhysicalSize::new(300, 150),
            PhysicalSize::new(768, 1024),
            tablet,
        ] {
            assert_eq!(
                resolve(initial, Some([768, 1024]), 1.5, 4096),
                (tablet, 1.5)
            );
        }
        let phone = PhysicalSize::new(1170, 2532);
        assert_eq!(resolve(tablet, Some([390, 844]), 3., 4096), (phone, 3.));
        let landscape = PhysicalSize::new(2532, 1170);
        assert_eq!(resolve(phone, Some([844, 390]), 3., 4096), (landscape, 3.));
        let zoomed_out = PhysicalSize::new(600, 450);
        assert_eq!(
            resolve(landscape, Some([800, 600]), 0.75, 4096),
            (zoomed_out, 0.75)
        );
    }

    #[test]
    fn preserve_fractional_rounding_and_limit_the_larger_side() {
        let rounded = PhysicalSize::new(488, 1051);
        assert_eq!(
            resolve(rounded, Some([391, 841]), 1.25, 4096),
            (rounded, 1.25)
        );
        assert_eq!(resolve(rounded, None, 1.25, 4096), (rounded, 1.25));
        assert_eq!(
            resolve(rounded, Some([0, 841]), 1.25, 4096),
            (rounded, 1.25)
        );
        let (surface, scale) = resolve(rounded, Some([4096, 2048]), 2., 4096);
        assert_eq!(surface, PhysicalSize::new(4096, 2048));
        assert!((surface.width as f32 / scale - 4096.).abs() < f32::EPSILON);
        assert!((surface.height as f32 / scale - 2048.).abs() < f32::EPSILON);
    }
}

//! The coordinates a person picked can be more precise than RGB8. A black
//! pixel has no hue or saturation in those bytes, but its controls still do.

use egui::{Id, Ui};

use super::{hsv_of, rgb_of, wheel_input};

/// A color editor's selected RGB and the exact HSV coordinates that made it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelColor {
    rgb: [u8; 3],
    hsv: [f32; 3],
}

impl WheelColor {
    /// Use the color's own hue whenever possible, and the previous hue on gray.
    #[must_use]
    pub fn new(rgb: [u8; 3], hue: f32) -> Self {
        let mut hsv = hsv_of(rgb);
        if hsv[1] == 0. {
            hsv[0] = hue.rem_euclid(360.);
        }
        Self { rgb, hsv }
    }

    /// The sRGB bytes the rest of the application sees.
    #[must_use]
    pub fn rgb(self) -> [u8; 3] {
        self.rgb
    }

    /// Hue in degrees, saturation and value from zero to one.
    #[must_use]
    pub fn hsv(self) -> [f32; 3] {
        self.hsv
    }

    /// Follow color changes from another control, retaining the exact
    /// coordinates through frames where the same bytes come back.
    pub fn sync(&mut self, rgb: [u8; 3]) {
        if self.rgb != rgb {
            *self = Self::new(rgb, self.hsv[0]);
        }
    }

    /// Set coordinates directly. Choosing a hue on plain black prepares
    /// its pigment for when value rises. An explicit saturation wins.
    pub fn set_hsv(&mut self, [h, s, v]: [f32; 3]) {
        let hue = h.rem_euclid(360.);
        let mut saturation = s.clamp(0., 1.);
        let value = v.clamp(0., 1.);
        if hue != self.hsv[0] && saturation == 0. && value == 0. && self.hsv[1] == 0. {
            saturation = 1.;
        }
        self.hsv = [hue, saturation, value];
        self.rgb = rgb_of(self.hsv);
    }

    /// Draw this color's wheel. Returns true for a pick even when only
    /// hue or saturation changed on a neutral color.
    pub fn show(&mut self, ui: &mut Ui, id: Id, side: f32) -> bool {
        wheel_input(ui, id, self, side).1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choosing_hue_on_black_then_raising_value_recovers_the_pigment() {
        let mut color = WheelColor::new([0; 3], 0.);
        color.set_hsv([240., 0., 0.]);
        assert_eq!(color.rgb(), [0; 3]);
        color.sync([0; 3]);
        let [h, s, _] = color.hsv();
        color.set_hsv([h, s, 0.8]);
        assert_eq!(color.rgb(), [0, 0, 204]);
        color.set_hsv([240., 0.25, 0.]);
        color.set_hsv([120., 0.25, 0.]);
        color.sync([0; 3]);
        let [h, s, _] = color.hsv();
        color.set_hsv([h, s, 1.]);
        assert_eq!(color.rgb(), [191, 255, 191]);
    }

    #[test]
    fn an_external_swatch_takes_its_own_hue_while_gray_keeps_the_previous_one() {
        let mut color = WheelColor::new([0, 255, 0], 10.);
        assert_eq!(color.hsv()[0], 120.);
        color.sync([128; 3]);
        assert_eq!(color.hsv()[0], 120.);
        assert_eq!(color.hsv()[1], 0.);
        color.set_hsv([303.123, 0.3, 0.0001]);
        color.sync(color.rgb());
        assert_eq!(color.hsv(), [303.123, 0.3, 0.0001]);
        color.sync([255, 0, 0]);
        assert_eq!(color.hsv(), [0., 1., 1.]);
    }
}

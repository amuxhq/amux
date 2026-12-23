use crate::paint::Rgba;

/// A colour as a screen names it: what it is in light, and in dark. Which one
/// is drawn is settled when painting, so a screen reads the same in both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Shade {
    pub light: Rgba,
    pub dark: Rgba,
}

impl Shade {
    pub const CLEAR: Self = Self {
        light: Rgba::CLEAR,
        dark: Rgba::CLEAR,
    };

    /// `0xRRGGBB` in light and in dark.
    pub const fn hex(light: u32, dark: u32) -> Self {
        Self {
            light: Rgba::hex(light),
            dark: Rgba::hex(dark),
        }
    }

    /// As strong as this, in light and in dark, out of 255.
    pub const fn alpha(self, light: u8, dark: u8) -> Self {
        let ([a, b, c, _], [d, e, f, _]) = (self.light.0, self.dark.0);
        Self {
            light: Rgba([a, b, c, light]),
            dark: Rgba([d, e, f, dark]),
        }
    }

    pub fn faded(self, by: f32) -> Self {
        Self {
            light: self.light.faded(by),
            dark: self.dark.faded(by),
        }
    }

    /// Some of the way to another.
    pub fn towards(self, other: Self, by: f32) -> Self {
        Self {
            light: self.light.towards(other.light, by),
            dark: self.dark.towards(other.dark, by),
        }
    }

    pub const fn now(self, dark: bool) -> Rgba {
        if dark { self.dark } else { self.light }
    }
}

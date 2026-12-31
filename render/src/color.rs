use codehud_theme::Rgba;

/// A color as the shaders take it: sRGB-encoded components from 0 to 1, premultiplied by its
/// opacity, as Core Animation and the browser composite them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Color {
    /// Red, premultiplied.
    pub r: f32,
    /// Green, premultiplied.
    pub g: f32,
    /// Blue, premultiplied.
    pub b: f32,
    /// Opacity.
    pub a: f32,
}

impl Color {
    /// Nothing at all.
    pub const TRANSPARENT: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// Full coverage, as a glass mask counts it.
    pub(crate) const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };

    /// The token's color, with its own opacity.
    #[must_use]
    pub fn token(color: Rgba) -> Self {
        let a = color.a.clamp(0.0, 1.0);
        Self {
            r: f32::from(color.r) / 255.0 * a,
            g: f32::from(color.g) / 255.0 * a,
            b: f32::from(color.b) / 255.0 * a,
            a,
        }
    }

    /// This color with its opacity multiplied by `opacity`.
    #[must_use]
    pub fn times(self, opacity: f32) -> Self {
        let k = opacity.clamp(0.0, 1.0);
        Self {
            r: self.r * k,
            g: self.g * k,
            b: self.b * k,
            a: self.a * k,
        }
    }

    pub(crate) fn array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }

    pub(crate) fn wgpu(self) -> wgpu::Color {
        wgpu::Color {
            r: f64::from(self.r),
            g: f64::from(self.g),
            b: f64::from(self.b),
            a: f64::from(self.a),
        }
    }

    /// The straight (not premultiplied) color as 8-bit sRGB, for glyphon's text and icon colors.
    pub(crate) fn straight8(self) -> [u8; 4] {
        if self.a <= 0.0 {
            return [0, 0, 0, 0];
        }
        let channel = |value: f32| (value / self.a * 255.0).round().clamp(0.0, 255.0) as u8;
        [
            channel(self.r),
            channel(self.g),
            channel(self.b),
            (self.a * 255.0).round().clamp(0.0, 255.0) as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_token_premultiplies_by_its_opacity() {
        let color = Color::token(Rgba {
            r: 255,
            g: 0,
            b: 51,
            a: 0.5,
        });
        assert_eq!(color.array(), [0.5, 0.0, 0.1, 0.5]);
    }

    #[test]
    fn test_straight8_undoes_the_premultiplication() {
        let color = Color::token(Rgba {
            r: 16,
            g: 18,
            b: 24,
            a: 0.85,
        });
        assert_eq!(color.straight8(), [16, 18, 24, 217]);
    }
}

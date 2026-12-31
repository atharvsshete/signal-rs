use serde::{Deserialize, Serialize};

/// 8-bit sRGB color representation shared across all frontends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_hex(hex: &str) -> Option<Self> {
        let stripped = hex.strip_prefix('#').unwrap_or(hex);
        if stripped.len() != 6 {
            return None;
        }
        let r = u8::from_str_radix(&stripped[0..2], 16).ok()?;
        let g = u8::from_str_radix(&stripped[2..4], 16).ok()?;
        let b = u8::from_str_radix(&stripped[4..6], 16).ok()?;
        Some(Self { r, g, b })
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub const fn as_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub fn as_f32_rgb(self) -> (f32, f32, f32) {
        (
            f32::from(self.r) / 255.0,
            f32::from(self.g) / 255.0,
            f32::from(self.b) / 255.0,
        )
    }

    /// WCAG 2.1 relative luminance in `[0.0, 1.0]`.
    pub fn relative_luminance(self) -> f64 {
        fn channel(c: u8) -> f64 {
            let srgb = f64::from(c) / 255.0;
            if srgb <= 0.04045 {
                srgb / 12.92
            } else {
                ((srgb + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
    }

    /// WCAG 2.1 contrast ratio in `[1.0, 21.0]`.
    pub fn contrast_ratio(self, other: Self) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }
}

/// Per-chat Signal bubble accent presets. Every preset keeps WCAG AA contrast
/// (>= 4.5:1) against white (`#FFFFFF`) message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChatColorPreset {
    SignalBlue,
    Ultramarine,
    Plum,
    Crimson,
    Forest,
    Teal,
    Slate,
}

impl ChatColorPreset {
    pub const ALL: [Self; 7] = [
        Self::SignalBlue,
        Self::Ultramarine,
        Self::Plum,
        Self::Crimson,
        Self::Forest,
        Self::Teal,
        Self::Slate,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::SignalBlue => "Signal Blue",
            Self::Ultramarine => "Ultramarine",
            Self::Plum => "Plum",
            Self::Crimson => "Crimson",
            Self::Forest => "Forest",
            Self::Teal => "Teal",
            Self::Slate => "Slate",
        }
    }

    pub const fn hex(self) -> &'static str {
        match self {
            Self::SignalBlue => "#2C6BED",
            Self::Ultramarine => "#3B5BDB",
            Self::Plum => "#7C3AED",
            Self::Crimson => "#C92A2A",
            // Slightly darkened from #2B8A3E to reach WCAG AA 4.5:1 on white.
            Self::Forest => "#2B873E",
            Self::Teal => "#0B7285",
            Self::Slate => "#495057",
        }
    }

    pub const fn rgb(self) -> Rgb {
        match self {
            Self::SignalBlue => Rgb::new(0x2C, 0x6B, 0xED),
            Self::Ultramarine => Rgb::new(0x3B, 0x5B, 0xDB),
            Self::Plum => Rgb::new(0x7C, 0x3A, 0xED),
            Self::Crimson => Rgb::new(0xC9, 0x2A, 0x2A),
            Self::Forest => Rgb::new(0x2B, 0x87, 0x3E),
            Self::Teal => Rgb::new(0x0B, 0x72, 0x85),
            Self::Slate => Rgb::new(0x49, 0x50, 0x57),
        }
    }
}

/// Pure AMOLED-first theme palette for `signal-rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AmoledPalette {
    /// True `#000000` OLED black canvas (pixels fully off).
    pub canvas: Rgb,
    /// Sidebar / navigation rail background.
    pub surface_1: Rgb,
    /// Elevated cards, incoming bubbles, composer box.
    pub surface_2: Rgb,
    /// Active selection, hover pills, picker tabs.
    pub surface_3: Rgb,
    /// Hairline dividers.
    pub border_subtle: Rgb,
    /// Focused inputs and badges.
    pub border_strong: Rgb,
    /// Signal Blue primary accent (`#2C6BED`).
    pub accent_signal_blue: Rgb,
    /// Hover state for Signal Blue.
    pub accent_signal_blue_hover: Rgb,
    /// Primary high-contrast foreground text.
    pub text_primary: Rgb,
    /// Secondary metadata / subtitles.
    pub text_secondary: Rgb,
    /// Muted timestamps / placeholders.
    pub text_muted: Rgb,
    /// Foreground text on Signal Blue surfaces.
    pub text_on_accent: Rgb,
    /// Outgoing message bubble fill.
    pub bubble_outgoing: Rgb,
    /// Incoming message bubble fill.
    pub bubble_incoming: Rgb,
    /// Semantic error / destructive action.
    pub danger: Rgb,
    /// Semantic success / online indicator.
    pub success: Rgb,
    /// Semantic warning.
    pub warning: Rgb,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContrastReport {
    pub primary_on_canvas: f64,
    pub primary_on_surface_2: f64,
    pub secondary_on_canvas: f64,
    pub secondary_on_surface_1: f64,
    pub text_on_accent: f64,
    pub accent_on_canvas: f64,
    pub passes_wcag_aa: bool,
}

impl Default for AmoledPalette {
    fn default() -> Self {
        Self::amoled()
    }
}

impl AmoledPalette {
    pub const fn amoled() -> Self {
        Self {
            canvas: Rgb::new(0x00, 0x00, 0x00),
            surface_1: Rgb::new(0x0A, 0x0A, 0x0C),
            surface_2: Rgb::new(0x12, 0x12, 0x15),
            surface_3: Rgb::new(0x1C, 0x1C, 0x21),
            border_subtle: Rgb::new(0x1F, 0x1F, 0x26),
            border_strong: Rgb::new(0x30, 0x30, 0x3A),
            accent_signal_blue: Rgb::new(0x2C, 0x6B, 0xED),
            accent_signal_blue_hover: Rgb::new(0x3B, 0x7A, 0xF5),
            text_primary: Rgb::new(0xF5, 0xF7, 0xFA),
            text_secondary: Rgb::new(0xA4, 0xAA, 0xB8),
            text_muted: Rgb::new(0x76, 0x7D, 0x8C),
            text_on_accent: Rgb::new(0xFF, 0xFF, 0xFF),
            bubble_outgoing: Rgb::new(0x2C, 0x6B, 0xED),
            bubble_incoming: Rgb::new(0x14, 0x14, 0x18),
            danger: Rgb::new(0xE5, 0x48, 0x4D),
            success: Rgb::new(0x30, 0xA4, 0x6C),
            warning: Rgb::new(0xF5, 0xA6, 0x23),
        }
    }

    pub fn is_true_black_canvas(&self) -> bool {
        self.canvas == Rgb::new(0, 0, 0)
    }

    pub fn validate_contrast(&self) -> ContrastReport {
        let primary_on_canvas = self.text_primary.contrast_ratio(self.canvas);
        let primary_on_surface_2 = self.text_primary.contrast_ratio(self.surface_2);
        let secondary_on_canvas = self.text_secondary.contrast_ratio(self.canvas);
        let secondary_on_surface_1 = self.text_secondary.contrast_ratio(self.surface_1);
        let text_on_accent = self.text_on_accent.contrast_ratio(self.accent_signal_blue);
        let accent_on_canvas = self.accent_signal_blue.contrast_ratio(self.canvas);

        let passes_wcag_aa = primary_on_canvas >= 7.0
            && primary_on_surface_2 >= 7.0
            && secondary_on_canvas >= 4.5
            && secondary_on_surface_1 >= 4.5
            && text_on_accent >= 4.5
            && accent_on_canvas >= 3.0;

        ContrastReport {
            primary_on_canvas,
            primary_on_surface_2,
            secondary_on_canvas,
            secondary_on_surface_1,
            text_on_accent,
            accent_on_canvas,
            passes_wcag_aa,
        }
    }
}

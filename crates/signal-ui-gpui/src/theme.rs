use gpui::{Rgba, rgb};
use signal_core::{AmoledPalette, Rgb};

pub fn to_gpui_color(color: Rgb) -> Rgba {
    rgb(color.as_u32())
}

#[derive(Debug, Clone, Copy)]
pub struct GpuiAmoledTheme {
    pub canvas: Rgba,
    pub surface_1: Rgba,
    pub surface_2: Rgba,
    pub surface_3: Rgba,
    pub border_subtle: Rgba,
    pub border_strong: Rgba,
    pub accent_signal_blue: Rgba,
    pub accent_signal_blue_hover: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub text_on_accent: Rgba,
    pub bubble_outgoing: Rgba,
    pub bubble_incoming: Rgba,
    pub danger: Rgba,
}

impl From<&AmoledPalette> for GpuiAmoledTheme {
    fn from(p: &AmoledPalette) -> Self {
        Self {
            canvas: to_gpui_color(p.canvas),
            surface_1: to_gpui_color(p.surface_1),
            surface_2: to_gpui_color(p.surface_2),
            surface_3: to_gpui_color(p.surface_3),
            border_subtle: to_gpui_color(p.border_subtle),
            border_strong: to_gpui_color(p.border_strong),
            accent_signal_blue: to_gpui_color(p.accent_signal_blue),
            accent_signal_blue_hover: to_gpui_color(p.accent_signal_blue_hover),
            text_primary: to_gpui_color(p.text_primary),
            text_secondary: to_gpui_color(p.text_secondary),
            text_muted: to_gpui_color(p.text_muted),
            text_on_accent: to_gpui_color(p.text_on_accent),
            bubble_outgoing: to_gpui_color(p.bubble_outgoing),
            bubble_incoming: to_gpui_color(p.bubble_incoming),
            danger: to_gpui_color(p.danger),
        }
    }
}

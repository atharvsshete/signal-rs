use iced::border::Radius;
use iced::theme::Palette;
use iced::widget::{button, container, text_input};
use iced::{Background, Border, Color, Theme};
use signal_core::{AmoledPalette, Rgb};

pub fn to_iced_color(rgb: Rgb) -> Color {
    let (r, g, b) = rgb.as_f32_rgb();
    Color::from_rgb(r, g, b)
}

pub fn amoled_iced_theme(palette: &AmoledPalette) -> Theme {
    Theme::custom(
        "Signal AMOLED".to_string(),
        Palette {
            background: to_iced_color(palette.canvas),
            text: to_iced_color(palette.text_primary),
            primary: to_iced_color(palette.accent_signal_blue),
            success: to_iced_color(palette.success),
            warning: to_iced_color(palette.warning),
            danger: to_iced_color(palette.danger),
        },
    )
}

pub fn surface_container(bg: Rgb, border: Option<Rgb>, radius: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(to_iced_color(bg))),
        border: Border {
            color: border.map(to_iced_color).unwrap_or(Color::TRANSPARENT),
            width: if border.is_some() { 1.0 } else { 0.0 },
            radius: Radius::from(radius),
        },
        ..Default::default()
    }
}

pub fn pill_button_style(
    bg: Rgb,
    hover_bg: Rgb,
    fg: Rgb,
    border: Option<Rgb>,
    radius: f32,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let fill = match status {
            button::Status::Hovered | button::Status::Pressed => to_iced_color(hover_bg),
            _ => to_iced_color(bg),
        };
        button::Style {
            background: Some(Background::Color(fill)),
            text_color: to_iced_color(fg),
            border: Border {
                color: border.map(to_iced_color).unwrap_or(Color::TRANSPARENT),
                width: if border.is_some() { 1.0 } else { 0.0 },
                radius: Radius::from(radius),
            },
            ..Default::default()
        }
    }
}

pub fn amoled_input_style(
    palette: AmoledPalette,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let border_color = match status {
            text_input::Status::Focused { .. } => to_iced_color(palette.accent_signal_blue),
            text_input::Status::Hovered => to_iced_color(palette.border_strong),
            _ => to_iced_color(palette.border_subtle),
        };
        text_input::Style {
            background: Background::Color(to_iced_color(palette.surface_1)),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: Radius::from(10.0),
            },
            icon: to_iced_color(palette.text_secondary),
            placeholder: to_iced_color(palette.text_muted),
            value: to_iced_color(palette.text_primary),
            selection: to_iced_color(palette.accent_signal_blue),
        }
    }
}

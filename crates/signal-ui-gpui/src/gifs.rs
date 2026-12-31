use std::path::{Path, PathBuf};

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};

#[derive(Debug, Clone, Copy)]
pub struct GifPreset {
    pub slug: &'static str,
    pub label: &'static str,
    pub tags: &'static str,
    pub color_a: [u8; 3],
    pub color_b: [u8; 3],
    pub accent: [u8; 3],
}

pub const GIF_PRESETS: &[GifPreset] = &[
    GifPreset {
        slug: "lol",
        label: "LOL",
        tags: "laugh funny hilarious crying haha",
        color_a: [38, 16, 84],
        color_b: [168, 36, 138],
        accent: [255, 221, 87],
    },
    GifPreset {
        slug: "celebrate",
        label: "PARTY",
        tags: "celebrate party confetti yay woohoo",
        color_a: [18, 52, 132],
        color_b: [32, 162, 198],
        accent: [255, 206, 68],
    },
    GifPreset {
        slug: "fire",
        label: "FIRE",
        tags: "lit hot awesome flame burn",
        color_a: [92, 16, 12],
        color_b: [224, 92, 22],
        accent: [255, 232, 112],
    },
    GifPreset {
        slug: "rocket",
        label: "SHIP IT",
        tags: "rocket ship launch fast moon go",
        color_a: [12, 24, 68],
        color_b: [44, 107, 237],
        accent: [126, 232, 250],
    },
    GifPreset {
        slug: "wow",
        label: "WOW",
        tags: "mind blown shocked boom omg",
        color_a: [66, 14, 94],
        color_b: [212, 52, 116],
        accent: [255, 236, 153],
    },
    GifPreset {
        slug: "nice",
        label: "NICE!",
        tags: "thumbs up ok yes agree good",
        color_a: [12, 68, 52],
        color_b: [32, 168, 112],
        accent: [204, 255, 224],
    },
    GifPreset {
        slug: "love",
        label: "LOVE",
        tags: "heart cute thanks adore",
        color_a: [108, 14, 48],
        color_b: [224, 58, 116],
        accent: [255, 214, 232],
    },
    GifPreset {
        slug: "clap",
        label: "BRAVO",
        tags: "applause clap congrats gg",
        color_a: [24, 44, 96],
        color_b: [88, 66, 212],
        accent: [255, 224, 102],
    },
];

pub fn filter_presets(query: &str) -> Vec<GifPreset> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        GIF_PRESETS.to_vec()
    } else {
        GIF_PRESETS
            .iter()
            .copied()
            .filter(|p| {
                p.label.to_ascii_lowercase().contains(&q)
                    || p.slug.contains(&q)
                    || p.tags.contains(&q)
            })
            .collect()
    }
}

/// Ensures a cached animated `.gif` preview exists on disk and returns its path.
pub fn ensure_cached_gif(cache_dir: &Path, preset: GifPreset) -> Option<PathBuf> {
    let path = cache_dir.join(format!("gif_{}.gif", preset.slug));
    if path.exists() {
        return Some(path);
    }
    let _ = std::fs::create_dir_all(cache_dir);
    let bytes = encode_animated_gif(preset).ok()?;
    std::fs::write(&path, bytes).ok()?;
    Some(path)
}

/// Encodes a looping 8-frame animated GIF89a reaction card (240x144).
pub fn encode_animated_gif(preset: GifPreset) -> Result<Vec<u8>, image::ImageError> {
    const W: u32 = 240;
    const H: u32 = 144;
    const FRAMES: u32 = 8;

    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        encoder.set_repeat(Repeat::Infinite)?;

        for frame_idx in 0..FRAMES {
            let phase = (frame_idx as f32) / (FRAMES as f32);
            let mut img = RgbaImage::new(W, H);

            // Animated diagonal gradient + subtle pulsing ring
            let cx = (W as f32) * 0.5;
            let cy = (H as f32) * 0.5;
            let ring_r = 26.0 + phase * 86.0;

            for y in 0..H {
                for x in 0..W {
                    let t = ((x as f32 / W as f32) * 0.65
                        + (y as f32 / H as f32) * 0.35
                        + (phase * std::f32::consts::TAU).sin() * 0.08)
                        .clamp(0.0, 1.0);
                    let mut r = lerp_u8(preset.color_a[0], preset.color_b[0], t);
                    let mut g = lerp_u8(preset.color_a[1], preset.color_b[1], t);
                    let mut b = lerp_u8(preset.color_a[2], preset.color_b[2], t);

                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let ring_delta = (dist - ring_r).abs();
                    if ring_delta < 3.0 {
                        let glow = (1.0 - ring_delta / 3.0) * 0.35;
                        r = lerp_u8(r, preset.accent[0], glow);
                        g = lerp_u8(g, preset.accent[1], glow);
                        b = lerp_u8(b, preset.accent[2], glow);
                    }
                    img.put_pixel(x, y, Rgba([r, g, b, 255]));
                }
            }

            // Floating animated sparkles
            for i in 0..6u32 {
                let angle =
                    (i as f32) * (std::f32::consts::TAU / 6.0) + phase * std::f32::consts::TAU;
                let sx = (cx + angle.cos() * 82.0) as i32;
                let sy = (cy + angle.sin() * 46.0) as i32;
                draw_sparkle(
                    &mut img,
                    sx,
                    sy,
                    Rgba([preset.accent[0], preset.accent[1], preset.accent[2], 255]),
                );
            }

            // Bold centered animated bouncing label
            let bounce = ((phase * std::f32::consts::TAU).sin() * 5.0).round() as i32;
            let scale = 4u32;
            let text_w = (preset.label.len() as u32) * (6 * scale) - scale;
            let start_x = ((W.saturating_sub(text_w)) / 2) as i32;
            let start_y = ((H.saturating_sub(7 * scale)) / 2) as i32 + bounce;

            // Drop shadow + bright white text
            draw_text(
                &mut img,
                preset.label,
                start_x + 2,
                start_y + 2,
                scale,
                Rgba([0, 0, 0, 255]),
            );
            draw_text(
                &mut img,
                preset.label,
                start_x,
                start_y,
                scale,
                Rgba([255, 255, 255, 255]),
            );

            let frame = Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(110, 1));
            encoder.encode_frame(frame)?;
        }
    }
    Ok(out)
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).clamp(0.0, 255.0) as u8
}

fn draw_sparkle(img: &mut RgbaImage, cx: i32, cy: i32, color: Rgba<u8>) {
    for d in -4..=4 {
        put_safe(img, cx + d, cy, color);
        put_safe(img, cx, cy + d, color);
    }
    for dx in -1..=1 {
        for dy in -1..=1 {
            put_safe(img, cx + dx, cy + dy, Rgba([255, 255, 255, 255]));
        }
    }
}

fn put_safe(img: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, color);
    }
}

fn draw_text(img: &mut RgbaImage, text: &str, x: i32, y: i32, scale: u32, color: Rgba<u8>) {
    let mut cursor_x = x;
    for ch in text.chars() {
        let rows = glyph_5x7(ch.to_ascii_uppercase());
        for (ry, row) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (row >> (4 - rx)) & 1 == 1 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            put_safe(
                                img,
                                cursor_x + (rx * scale as i32) + sx as i32,
                                y + (ry as i32 * scale as i32) + sy as i32,
                                color,
                            );
                        }
                    }
                }
            }
        }
        cursor_x += (6 * scale) as i32;
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        _ => [0x00; 7],
    }
}

use std::io::Write;
use std::path::{Path, PathBuf};

use image::codecs::gif::{GifEncoder, Repeat};
use image::{Delay, Frame, Rgba, RgbaImage};

const GIF_WIDTH: u32 = 240;
const GIF_HEIGHT: u32 = 144;
const GIF_FRAMES: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        slug: "rofl",
        label: "ROFL",
        tags: "laugh rofl lmao haha tears rolling funny",
        color_a: [78, 22, 108],
        color_b: [232, 84, 62],
        accent: [255, 232, 128],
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
        tags: "lit hot awesome flame burn reaction",
        color_a: [92, 16, 12],
        color_b: [224, 92, 22],
        accent: [255, 232, 112],
    },
    GifPreset {
        slug: "rocket",
        label: "SHIP IT",
        tags: "rocket ship launch fast moon go coding deploy",
        color_a: [12, 24, 68],
        color_b: [44, 107, 237],
        accent: [126, 232, 250],
    },
    GifPreset {
        slug: "wow",
        label: "WOW",
        tags: "mind blown shocked boom omg reaction",
        color_a: [66, 14, 94],
        color_b: [212, 52, 116],
        accent: [255, 236, 153],
    },
    GifPreset {
        slug: "nice",
        label: "NICE!",
        tags: "thumbs up ok yes agree good reaction",
        color_a: [12, 68, 52],
        color_b: [32, 168, 112],
        accent: [204, 255, 224],
    },
    GifPreset {
        slug: "love",
        label: "LOVE",
        tags: "heart cute thanks adore reaction",
        color_a: [108, 14, 48],
        color_b: [224, 58, 116],
        accent: [255, 214, 232],
    },
    GifPreset {
        slug: "clap",
        label: "BRAVO",
        tags: "applause clap congrats celebrate gg",
        color_a: [24, 44, 96],
        color_b: [88, 66, 212],
        accent: [255, 224, 102],
    },
    GifPreset {
        slug: "gg",
        label: "GG WP",
        tags: "celebrate victory win game clutch congrats gg",
        color_a: [20, 74, 92],
        color_b: [44, 107, 237],
        accent: [168, 255, 206],
    },
    GifPreset {
        slug: "hello",
        label: "HELLO",
        tags: "hi hey hello wave welcome yo greeting greetings",
        color_a: [18, 72, 112],
        color_b: [48, 184, 164],
        accent: [255, 238, 148],
    },
    GifPreset {
        slug: "thanks",
        label: "THANKS",
        tags: "ty thanks thank you appreciate cheers grateful greeting",
        color_a: [58, 28, 96],
        color_b: [118, 82, 228],
        accent: [255, 214, 140],
    },
    GifPreset {
        slug: "rust",
        label: "RUST!",
        tags: "rust ferris cargo crab coding borrow checker",
        color_a: [78, 28, 10],
        color_b: [212, 96, 36],
        accent: [255, 224, 178],
    },
    GifPreset {
        slug: "lgtm",
        label: "LGTM!",
        tags: "lgtm approved merge pr code review coding",
        color_a: [10, 56, 48],
        color_b: [36, 154, 142],
        accent: [152, 255, 214],
    },
    GifPreset {
        slug: "boom",
        label: "BOOM!",
        tags: "boom mindblown explode epic crash bang reaction",
        color_a: [84, 12, 54],
        color_b: [232, 68, 42],
        accent: [255, 240, 128],
    },
    GifPreset {
        slug: "oops",
        label: "OOPS!",
        tags: "oops sorry fail facepalm mybad awkward bug reaction",
        color_a: [44, 30, 74],
        color_b: [158, 76, 188],
        accent: [255, 198, 224],
    },
];

/// Returns `true` when `bytes` begins with a valid `GIF89a` or `GIF87a` header.
pub fn validate_gif_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF89a") || bytes.starts_with(b"GIF87a")
}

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
                    || p.slug.to_ascii_lowercase().contains(&q)
                    || p.tags.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }
}

/// Ensures a cached animated `.gif` preview exists on disk and returns its path.
/// Reuses an existing file when it passes [`validate_gif_bytes`], and regenerates
/// atomically if missing or corrupt.
pub fn ensure_cached_gif(cache_dir: &Path, preset: GifPreset) -> Option<PathBuf> {
    let path = cache_dir.join(format!("gif_{}.gif", preset.slug));
    if let Ok(existing) = std::fs::read(&path)
        && validate_gif_bytes(&existing)
    {
        return Some(path);
    }
    std::fs::create_dir_all(cache_dir).ok()?;
    let bytes = encode_animated_gif(preset).ok()?;
    let mut tmp = tempfile::NamedTempFile::new_in(cache_dir).ok()?;
    tmp.write_all(&bytes).ok()?;
    tmp.flush().ok()?;
    tmp.persist(&path).ok()?;
    Some(path)
}

/// Encodes a looping 8-frame animated GIF89a reaction card (240x144).
pub fn encode_animated_gif(preset: GifPreset) -> Result<Vec<u8>, image::ImageError> {
    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new_with_speed(&mut out, 10);
        encoder.set_repeat(Repeat::Infinite)?;

        for frame_idx in 0..GIF_FRAMES {
            let phase = (frame_idx as f32) / (GIF_FRAMES as f32);
            let mut img = RgbaImage::new(GIF_WIDTH, GIF_HEIGHT);

            // Animated diagonal gradient + dual pulsing concentric rings
            let cx = (GIF_WIDTH as f32) * 0.5;
            let cy = (GIF_HEIGHT as f32) * 0.5;
            let ring_r1 = 22.0 + phase * 92.0;
            let ring_r2 = 22.0 + ((phase + 0.5).fract()) * 92.0;
            let wave = (phase * std::f32::consts::TAU).sin() * 0.08;

            for y in 0..GIF_HEIGHT {
                for x in 0..GIF_WIDTH {
                    let t = ((x as f32 / GIF_WIDTH as f32) * 0.65
                        + (y as f32 / GIF_HEIGHT as f32) * 0.35
                        + wave)
                        .clamp(0.0, 1.0);
                    let mut r = lerp_u8(preset.color_a[0], preset.color_b[0], t);
                    let mut g = lerp_u8(preset.color_a[1], preset.color_b[1], t);
                    let mut b = lerp_u8(preset.color_a[2], preset.color_b[2], t);

                    let dx = x as f32 - cx;
                    let dy = y as f32 - cy;
                    let dist = (dx * dx + dy * dy).sqrt();

                    for ring_r in [ring_r1, ring_r2] {
                        let ring_delta = (dist - ring_r).abs();
                        if ring_delta < 3.5 {
                            let glow = (1.0 - ring_delta / 3.5) * 0.35;
                            r = lerp_u8(r, preset.accent[0], glow);
                            g = lerp_u8(g, preset.accent[1], glow);
                            b = lerp_u8(b, preset.accent[2], glow);
                        }
                    }

                    img.put_pixel(x, y, Rgba([r, g, b, 255]));
                }
            }

            // Floating animated sparkles with alternating twinkle radius
            for i in 0..6u32 {
                let angle =
                    (i as f32) * (std::f32::consts::TAU / 6.0) + phase * std::f32::consts::TAU;
                let orbit_x = 84.0 + ((phase * std::f32::consts::TAU + i as f32).sin() * 6.0);
                let orbit_y = 46.0 + ((phase * std::f32::consts::TAU + i as f32).cos() * 4.0);
                let sx = (cx + angle.cos() * orbit_x) as i32;
                let sy = (cy + angle.sin() * orbit_y) as i32;
                let radius = if (i + frame_idx) % 2 == 0 { 5 } else { 3 };
                draw_sparkle(
                    &mut img,
                    sx,
                    sy,
                    radius,
                    Rgba([preset.accent[0], preset.accent[1], preset.accent[2], 255]),
                );
            }

            // Bold centered animated bouncing label with automatic scaling
            let char_count = preset.label.chars().count() as u32;
            let scale = fit_label_scale(char_count, GIF_WIDTH.saturating_sub(24));
            let text_w = if char_count == 0 {
                0
            } else {
                char_count * (6 * scale) - scale
            };
            let text_h = 7 * scale;
            let bounce = ((phase * std::f32::consts::TAU).sin() * 5.0).round() as i32;
            let start_x = ((GIF_WIDTH.saturating_sub(text_w)) / 2) as i32;
            let start_y = ((GIF_HEIGHT.saturating_sub(text_h)) / 2) as i32 + bounce;

            // Subtle dark translucent pill behind label for strong contrast
            if char_count > 0 {
                draw_rounded_backdrop(
                    &mut img,
                    start_x - 12,
                    start_y - 8,
                    text_w as i32 + 24,
                    text_h as i32 + 16,
                    10,
                    0.38,
                );
            }

            // Drop shadow + crisp white text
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

fn fit_label_scale(char_count: u32, max_width: u32) -> u32 {
    if char_count == 0 {
        return 4;
    }
    for candidate in (1..=4).rev() {
        let width = char_count * (6 * candidate) - candidate;
        if width <= max_width {
            return candidate;
        }
    }
    1
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t).clamp(0.0, 255.0) as u8
}

fn draw_rounded_backdrop(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    radius: i32,
    alpha: f32,
) {
    let x1 = x0 + w;
    let y1 = y0 + h;
    let r = radius.min(w / 2).min(h / 2).max(0);
    let r_sq = (r * r) as f32;

    for y in y0.max(0)..y1.min(img.height() as i32) {
        for x in x0.max(0)..x1.min(img.width() as i32) {
            let nx = if x < x0 + r {
                x0 + r - x
            } else if x >= x1 - r {
                x - (x1 - r - 1)
            } else {
                0
            };
            let ny = if y < y0 + r {
                y0 + r - y
            } else if y >= y1 - r {
                y - (y1 - r - 1)
            } else {
                0
            };
            if ((nx * nx + ny * ny) as f32) <= r_sq {
                let p = img.get_pixel_mut(x as u32, y as u32);
                p.0[0] = lerp_u8(p.0[0], 0, alpha);
                p.0[1] = lerp_u8(p.0[1], 0, alpha);
                p.0[2] = lerp_u8(p.0[2], 0, alpha);
            }
        }
    }
}

fn draw_sparkle(img: &mut RgbaImage, cx: i32, cy: i32, radius: i32, color: Rgba<u8>) {
    for d in -radius..=radius {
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
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x12, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x10, 0x1E, 0x01, 0x01, 0x1E],
        '6' => [0x0E, 0x10, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x01, 0x0E],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        ':' => [0x00, 0x04, 0x04, 0x00, 0x04, 0x04, 0x00],
        '\'' => [0x04, 0x04, 0x08, 0x00, 0x00, 0x00, 0x00],
        _ => [0x00; 7],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::codecs::gif::GifDecoder;
    use image::{AnimationDecoder, GenericImageView};
    use std::collections::HashSet;
    use std::io::Cursor;

    #[test]
    fn gif_presets_are_curated_distinct_and_cover_categories() {
        assert!(
            GIF_PRESETS.len() >= 12,
            "expected at least 12 GIF presets, got {}",
            GIF_PRESETS.len()
        );

        let mut slugs = HashSet::new();
        for preset in GIF_PRESETS {
            assert!(!preset.slug.is_empty());
            assert!(!preset.label.is_empty());
            assert!(!preset.tags.is_empty());
            assert!(
                slugs.insert(preset.slug),
                "duplicate preset slug: {}",
                preset.slug
            );
        }

        // Verify coverage across laughs, reactions, celebrations, greetings, and coding/Rust.
        assert!(!filter_presets("laugh").is_empty());
        assert!(!filter_presets("wow").is_empty());
        assert!(!filter_presets("celebrate").is_empty());
        assert!(!filter_presets("hello").is_empty());
        assert!(!filter_presets("rust").is_empty());
    }

    #[test]
    fn encode_animated_gif_produces_valid_multiframe_240x144_gif89a() {
        let preset = GIF_PRESETS[0];
        let bytes = encode_animated_gif(preset).expect("encode_animated_gif should succeed");

        assert!(
            bytes.starts_with(b"GIF89a"),
            "encoded GIF must start with GIF89a header"
        );
        assert!(validate_gif_bytes(&bytes));

        let decoded = image::load_from_memory(&bytes).expect("image::load_from_memory must decode");
        assert_eq!(decoded.dimensions(), (240, 144));

        let decoder = GifDecoder::new(Cursor::new(&bytes)).expect("GifDecoder must open bytes");
        let frames = decoder
            .into_frames()
            .collect_frames()
            .expect("must decode animation frames");
        assert!(
            frames.len() >= 8,
            "expected at least 8 frames, got {}",
            frames.len()
        );
        for frame in &frames {
            assert_eq!(frame.buffer().dimensions(), (240, 144));
        }

        // Encoding must be deterministic.
        let bytes_again = encode_animated_gif(preset).expect("second encode should succeed");
        assert_eq!(bytes, bytes_again);
    }

    #[test]
    fn all_presets_render_and_fit_valid_gif89a() {
        for preset in GIF_PRESETS {
            let bytes = encode_animated_gif(*preset)
                .unwrap_or_else(|e| panic!("preset {} failed to encode: {e}", preset.slug));
            assert!(
                validate_gif_bytes(&bytes),
                "preset {} produced invalid GIF header",
                preset.slug
            );
            let decoded = image::load_from_memory(&bytes)
                .unwrap_or_else(|e| panic!("preset {} failed to decode: {e}", preset.slug));
            assert_eq!(decoded.dimensions(), (240, 144));
        }
    }

    #[test]
    fn filter_presets_matches_label_slug_and_tags_case_insensitively() {
        // Empty / whitespace returns all presets.
        assert_eq!(filter_presets("").len(), GIF_PRESETS.len());
        assert_eq!(filter_presets("   \t ").len(), GIF_PRESETS.len());

        // Label match (mixed case).
        let by_label = filter_presets("ShIp It");
        assert!(by_label.iter().any(|p| p.slug == "rocket"));

        // Slug match (upper case).
        let by_slug = filter_presets("CELEBRATE");
        assert!(by_slug.iter().any(|p| p.slug == "celebrate"));

        // Tag match (mixed case with padding).
        let by_tag = filter_presets("  CoNfEtTi  ");
        assert!(by_tag.iter().any(|p| p.slug == "celebrate"));

        // Coding / Rust tag match.
        let by_rust = filter_presets("FeRrIs");
        assert!(by_rust.iter().any(|p| p.slug == "rust"));

        // Non-matching query returns empty.
        assert!(filter_presets("zzzz-no-such-gif-preset").is_empty());
    }

    #[test]
    fn ensure_cached_gif_writes_reuses_and_heals_disk_cache() {
        let dir = tempfile::tempdir().expect("tempdir");
        let cache_dir = dir.path().join("nested").join("gif-cache");
        let preset = GIF_PRESETS[0];

        // First call creates the directory and writes the .gif file.
        let path1 = ensure_cached_gif(&cache_dir, preset).expect("should create cached gif");
        assert_eq!(path1.extension().and_then(|e| e.to_str()), Some("gif"));
        assert!(path1.exists());
        let first_bytes = std::fs::read(&path1).expect("read cached gif");
        assert!(validate_gif_bytes(&first_bytes));

        // Second call returns the exact same path and reuses the existing file.
        let path2 = ensure_cached_gif(&cache_dir, preset).expect("should reuse cached gif");
        assert_eq!(path1, path2);
        let second_bytes = std::fs::read(&path2).expect("read reused gif");
        assert_eq!(first_bytes, second_bytes);

        // Sentinel valid GIF89a header proves reuse without overwriting.
        let sentinel = b"GIF89a-sentinel-reuse".to_vec();
        std::fs::write(&path1, &sentinel).expect("write sentinel");
        let path3 = ensure_cached_gif(&cache_dir, preset).expect("should keep valid cached gif");
        assert_eq!(path1, path3);
        assert_eq!(std::fs::read(&path3).expect("read sentinel"), sentinel);

        // Corrupt file on disk is regenerated automatically.
        std::fs::write(&path1, b"not a gif").expect("write corrupt bytes");
        let path4 = ensure_cached_gif(&cache_dir, preset).expect("should heal corrupt cache");
        assert_eq!(path1, path4);
        let healed_bytes = std::fs::read(&path4).expect("read healed gif");
        assert!(validate_gif_bytes(&healed_bytes));
        assert_eq!(healed_bytes, first_bytes);
    }

    #[test]
    fn validate_gif_bytes_accepts_valid_headers_and_rejects_garbage() {
        let real = encode_animated_gif(GIF_PRESETS[0]).expect("encode preset");
        assert!(validate_gif_bytes(&real));
        assert!(validate_gif_bytes(b"GIF89a\x01\x00\x01\x00"));
        assert!(validate_gif_bytes(b"GIF87a\x01\x00\x01\x00"));

        assert!(!validate_gif_bytes(b""));
        assert!(!validate_gif_bytes(b"GIF89"));
        assert!(!validate_gif_bytes(b"GIF88a\x01\x00\x01\x00"));
        assert!(!validate_gif_bytes(b"\x89PNG\r\n\x1a\n"));
        assert!(!validate_gif_bytes(b"\xFF\xD8\xFF\xE0JFIF"));
        assert!(!validate_gif_bytes(b"garbage bytes here"));
    }
}

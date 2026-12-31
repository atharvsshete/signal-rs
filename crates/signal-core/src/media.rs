use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use image::{ImageFormat as RawImageFormat, ImageReader, Rgb as ImgRgb, RgbImage};
use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};
use crate::models::{FileAttachment, ImageFormat, PictureAttachment};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaLimits {
    pub max_bytes: u64,
    pub max_width: u32,
    pub max_height: u32,
}

impl Default for MediaLimits {
    fn default() -> Self {
        Self {
            max_bytes: 10 * 1024 * 1024, // 10 MiB
            max_width: 4096,
            max_height: 4096,
        }
    }
}

/// Validates that raw image bytes are one of PNG, JPEG, WebP, or GIF and
/// satisfy byte-size and pixel-dimension limits.
pub fn validate_image_bytes(
    bytes: &[u8],
    limits: &MediaLimits,
) -> CoreResult<(ImageFormat, u32, u32)> {
    if bytes.is_empty() {
        return Err(CoreError::InvalidImage("image payload is empty".into()));
    }

    let actual_size = bytes.len() as u64;
    if actual_size > limits.max_bytes {
        return Err(CoreError::ImageTooLarge {
            actual: actual_size,
            max: limits.max_bytes,
        });
    }

    let raw_fmt = image::guess_format(bytes)
        .map_err(|e| CoreError::InvalidImage(format!("unrecognized image header: {e}")))?;

    let format = match raw_fmt {
        RawImageFormat::Png => ImageFormat::Png,
        RawImageFormat::Jpeg => ImageFormat::Jpeg,
        RawImageFormat::WebP => ImageFormat::Webp,
        RawImageFormat::Gif => ImageFormat::Gif,
        other => {
            return Err(CoreError::InvalidImage(format!(
                "unsupported image format: {other:?} (supported: PNG, JPEG, WebP, GIF)"
            )));
        }
    };

    let reader = ImageReader::with_format(Cursor::new(bytes), raw_fmt);
    let (width, height) = reader
        .into_dimensions()
        .map_err(|e| CoreError::InvalidImage(format!("failed to read image dimensions: {e}")))?;

    if width == 0 || height == 0 {
        return Err(CoreError::InvalidImage(
            "image dimensions must be positive".into(),
        ));
    }

    if width > limits.max_width || height > limits.max_height {
        return Err(CoreError::ImageDimensionsExceeded {
            width,
            height,
            max_width: limits.max_width,
            max_height: limits.max_height,
        });
    }

    Ok((format, width, height))
}

/// Content-addressed local media store keyed by SHA-256 hex digest.
#[derive(Debug, Clone)]
pub struct MediaStore {
    root: PathBuf,
    limits: MediaLimits,
}

impl MediaStore {
    pub fn new(root: impl AsRef<Path>) -> CoreResult<Self> {
        Self::with_limits(root, MediaLimits::default())
    }

    pub fn with_limits(root: impl AsRef<Path>, limits: MediaLimits) -> CoreResult<Self> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(&root)?;
        Ok(Self { root, limits })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn limits(&self) -> MediaLimits {
        self.limits
    }

    pub fn path_for(&self, hash: &str, format: ImageFormat) -> PathBuf {
        let shard = if hash.len() >= 2 { &hash[0..2] } else { "00" };
        self.root
            .join(shard)
            .join(format!("{hash}.{}", format.extension()))
    }

    pub fn exists(&self, hash: &str, format: ImageFormat) -> bool {
        self.path_for(hash, format).is_file()
    }

    /// Validates, hashes, deduplicates, and writes an image attachment to local storage.
    pub fn store_picture(
        &self,
        bytes: &[u8],
        filename: impl Into<String>,
        caption: Option<String>,
    ) -> CoreResult<PictureAttachment> {
        let (format, width, height) = validate_image_bytes(bytes, &self.limits)?;

        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let hash = hex_lower(&hasher.finalize());

        let dest = self.path_for(&hash, format);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        if !dest.exists() {
            fs::write(&dest, bytes)?;
        }

        let clean_caption = caption.and_then(|c| {
            let trimmed = c.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed)
            }
        });

        Ok(PictureAttachment {
            hash,
            filename: filename.into(),
            format,
            width,
            height,
            size_bytes: bytes.len() as u64,
            caption: clean_caption,
            view_once: false,
            viewed_at_ms: None,
        })
    }

    pub fn read_bytes(&self, hash: &str, format: ImageFormat) -> CoreResult<Vec<u8>> {
        let path = self.path_for(hash, format);
        if !path.is_file() {
            return Err(CoreError::MediaNotFound(hash.to_string()));
        }
        Ok(fs::read(path)?)
    }

    pub fn store_generic_file(
        &self,
        bytes: &[u8],
        filename: impl Into<String>,
        mime_type: impl Into<String>,
    ) -> CoreResult<FileAttachment> {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let hash = hex_lower(&hasher.finalize());
        let shard = if hash.len() >= 2 { &hash[0..2] } else { "00" };
        let dir = self.root.join(shard);
        fs::create_dir_all(&dir)?;
        let dest = dir.join(&hash);
        if !dest.exists() {
            fs::write(&dest, bytes)?;
        }
        Ok(FileAttachment {
            hash,
            filename: filename.into(),
            mime_type: mime_type.into(),
            size_bytes: bytes.len() as u64,
        })
    }
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Generates a deterministic gradient PNG in memory (useful for demo chats and tests).
pub fn generate_sample_png(width: u32, height: u32, accent: (u8, u8, u8)) -> CoreResult<Vec<u8>> {
    let mut img = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 / width.max(1) as f32;
            let fy = y as f32 / height.max(1) as f32;
            let r = (f32::from(accent.0) * (0.25 + 0.75 * fx)) as u8;
            let g = (f32::from(accent.1) * (0.20 + 0.80 * fy)) as u8;
            let b = (f32::from(accent.2) * (0.35 + 0.65 * (1.0 - fx * 0.5))) as u8;
            img.put_pixel(x, y, ImgRgb([r, g, b]));
        }
    }
    let mut buf = Cursor::new(Vec::new());
    img.write_to(&mut buf, RawImageFormat::Png)
        .map_err(|e| CoreError::InvalidImage(format!("failed to encode sample png: {e}")))?;
    Ok(buf.into_inner())
}

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::models::StickerRef;

/// Parses a Signal sticker pack URL of the form
/// `https://signal.art/addstickers/#pack_id=<hex>&pack_key=<hex>`.
/// Returns `Some((pack_id, pack_key))` when both values are non-empty hex strings.
pub fn parse_signal_sticker_pack_url(url: &str) -> Option<(String, String)> {
    let fragment = url
        .trim()
        .strip_prefix("https://signal.art/addstickers/#")?;
    let mut pack_id: Option<&str> = None;
    let mut pack_key: Option<&str> = None;

    for pair in fragment.split('&') {
        let (key, value) = pair.split_once('=')?;
        let is_valid_hex = !value.is_empty() && value.chars().all(|ch| ch.is_ascii_hexdigit());
        match key {
            "pack_id" if pack_id.is_none() && is_valid_hex => pack_id = Some(value),
            "pack_key" if pack_key.is_none() && is_valid_hex => pack_key = Some(value),
            _ => return None,
        }
    }

    Some((pack_id?.to_string(), pack_key?.to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sticker {
    pub id: String,
    pub pack_id: String,
    pub emoji: String,
    pub label: String,
    pub accent_hex: String,
    pub image_hash: Option<String>,
}

impl Sticker {
    pub fn to_ref(&self) -> StickerRef {
        StickerRef {
            pack_id: self.pack_id.clone(),
            sticker_id: self.id.clone(),
            emoji: self.emoji.clone(),
            label: self.label.clone(),
            accent_hex: self.accent_hex.clone(),
            image_hash: self.image_hash.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerPack {
    pub id: String,
    pub title: String,
    pub author: String,
    pub is_builtin: bool,
    pub stickers: Vec<Sticker>,
}

#[derive(Debug, Clone)]
pub struct StickerRegistry {
    packs: Vec<StickerPack>,
}

impl Default for StickerRegistry {
    fn default() -> Self {
        Self::with_builtins()
    }
}

impl StickerRegistry {
    pub fn with_builtins() -> Self {
        let packs = vec![
            StickerPack {
                id: "signal-midnight-cats".into(),
                title: "Midnight Cats".into(),
                author: "signal-rs".into(),
                is_builtin: true,
                stickers: vec![
                    Sticker {
                        id: "cat-wave".into(),
                        pack_id: "signal-midnight-cats".into(),
                        emoji: "🐈‍⬛".into(),
                        label: "Hello Dark".into(),
                        accent_hex: "#2C6BED".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "cat-coffee".into(),
                        pack_id: "signal-midnight-cats".into(),
                        emoji: "☕".into(),
                        label: "Night Brew".into(),
                        accent_hex: "#D97706".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "cat-sleep".into(),
                        pack_id: "signal-midnight-cats".into(),
                        emoji: "🌙".into(),
                        label: "AMOLED Nap".into(),
                        accent_hex: "#7C3AED".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "cat-love".into(),
                        pack_id: "signal-midnight-cats".into(),
                        emoji: "💙".into(),
                        label: "Pure Love".into(),
                        accent_hex: "#2563EB".into(),
                        image_hash: None,
                    },
                ],
            },
            StickerPack {
                id: "signal-privacy-vibes".into(),
                title: "Privacy Vibes".into(),
                author: "signal-rs".into(),
                is_builtin: true,
                stickers: vec![
                    Sticker {
                        id: "priv-lock".into(),
                        pack_id: "signal-privacy-vibes".into(),
                        emoji: "🔒".into(),
                        label: "Encrypted".into(),
                        accent_hex: "#2C6BED".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "priv-rust".into(),
                        pack_id: "signal-privacy-vibes".into(),
                        emoji: "🦀".into(),
                        label: "Blazing Fast".into(),
                        accent_hex: "#EA580C".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "priv-shield".into(),
                        pack_id: "signal-privacy-vibes".into(),
                        emoji: "🛡️".into(),
                        label: "Verified".into(),
                        accent_hex: "#16A34A".into(),
                        image_hash: None,
                    },
                    Sticker {
                        id: "priv-rocket".into(),
                        pack_id: "signal-privacy-vibes".into(),
                        emoji: "🚀".into(),
                        label: "Ship It".into(),
                        accent_hex: "#0891B2".into(),
                        image_hash: None,
                    },
                ],
            },
        ];
        Self { packs }
    }

    pub fn packs(&self) -> &[StickerPack] {
        &self.packs
    }

    pub fn import_pack_from_json(&mut self, json: &str) -> CoreResult<StickerPack> {
        let mut pack: StickerPack = serde_json::from_str(json)?;
        if pack.id.trim().is_empty() {
            return Err(CoreError::Service("sticker pack id cannot be empty".into()));
        }
        pack.is_builtin = false;
        for sticker in &mut pack.stickers {
            sticker.pack_id = pack.id.clone();
        }
        self.install_pack(pack.clone());
        Ok(pack)
    }

    pub fn get_pack(&self, pack_id: &str) -> Option<&StickerPack> {
        self.packs.iter().find(|p| p.id == pack_id)
    }

    pub fn install_pack(&mut self, pack: StickerPack) {
        if let Some(existing) = self.packs.iter_mut().find(|p| p.id == pack.id) {
            *existing = pack;
        } else {
            self.packs.push(pack);
        }
    }

    pub fn remove_pack(&mut self, pack_id: &str) -> CoreResult<()> {
        let idx = self
            .packs
            .iter()
            .position(|p| p.id == pack_id)
            .ok_or_else(|| CoreError::StickerPackNotFound(pack_id.to_string()))?;
        self.packs.remove(idx);
        Ok(())
    }

    pub fn find_sticker(&self, pack_id: &str, sticker_id: &str) -> CoreResult<&Sticker> {
        let pack = self
            .get_pack(pack_id)
            .ok_or_else(|| CoreError::StickerPackNotFound(pack_id.to_string()))?;
        pack.stickers
            .iter()
            .find(|s| s.id == sticker_id)
            .ok_or_else(|| CoreError::StickerNotFound {
                pack_id: pack_id.to_string(),
                sticker_id: sticker_id.to_string(),
            })
    }

    pub fn search(&self, query: &str) -> Vec<&Sticker> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.packs.iter().flat_map(|p| p.stickers.iter()).collect();
        }
        self.packs
            .iter()
            .flat_map(|p| p.stickers.iter())
            .filter(|s| {
                s.label.to_lowercase().contains(&q)
                    || s.emoji.contains(&q)
                    || s.id.to_lowercase().contains(&q)
            })
            .collect()
    }
}

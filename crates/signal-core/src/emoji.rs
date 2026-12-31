use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EmojiCategory {
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl EmojiCategory {
    pub const ALL: &'static [EmojiCategory] = &[
        EmojiCategory::Smileys,
        EmojiCategory::People,
        EmojiCategory::Animals,
        EmojiCategory::Food,
        EmojiCategory::Travel,
        EmojiCategory::Activities,
        EmojiCategory::Objects,
        EmojiCategory::Symbols,
        EmojiCategory::Flags,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smileys => "Smileys & Emotion",
            Self::People => "People & Body",
            Self::Animals => "Animals & Nature",
            Self::Food => "Food & Drink",
            Self::Travel => "Travel & Places",
            Self::Activities => "Activities",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Smileys => "😀",
            Self::People => "👍",
            Self::Animals => "🐻",
            Self::Food => "☕",
            Self::Travel => "🚀",
            Self::Activities => "⚽",
            Self::Objects => "🔒",
            Self::Symbols => "❤️",
            Self::Flags => "🏳️",
        }
    }

    fn from_group(group: emojis::Group) -> Self {
        match group {
            emojis::Group::SmileysAndEmotion => Self::Smileys,
            emojis::Group::PeopleAndBody => Self::People,
            emojis::Group::AnimalsAndNature => Self::Animals,
            emojis::Group::FoodAndDrink => Self::Food,
            emojis::Group::TravelAndPlaces => Self::Travel,
            emojis::Group::Activities => Self::Activities,
            emojis::Group::Objects => Self::Objects,
            emojis::Group::Symbols => Self::Symbols,
            emojis::Group::Flags => Self::Flags,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiEntry {
    pub glyph: &'static str,
    pub name: &'static str,
    pub shortcodes: &'static [&'static str],
    pub keywords: &'static [&'static str],
    pub category: EmojiCategory,
}

pub const QUICK_REACTIONS: &[&str] = &["👍", "❤️", "😂", "😮", "😢", "🙏"];

/// Signal-specific and legacy shortcode aliases mapped to canonical glyphs.
const SIGNAL_ALIASES: &[(&str, &str)] = &[
    ("encrypted", "🔒"),
    ("lock", "🔒"),
    ("amoled", "🖤"),
    ("amoled_heart", "🖤"),
    ("rust", "🦀"),
    ("signal_heart", "💙"),
    ("secure", "🛡️"),
    ("thumbs_up", "👍"),
    ("thumbs_down", "👎"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkinTone {
    Default,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

impl SkinTone {
    pub const ALL: &'static [SkinTone] = &[
        SkinTone::Default,
        SkinTone::Light,
        SkinTone::MediumLight,
        SkinTone::Medium,
        SkinTone::MediumDark,
        SkinTone::Dark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Light => "Light",
            Self::MediumLight => "Medium-Light",
            Self::Medium => "Medium",
            Self::MediumDark => "Medium-Dark",
            Self::Dark => "Dark",
        }
    }

    pub fn swatch(self) -> &'static str {
        match self {
            Self::Default => "✋",
            Self::Light => "🏻",
            Self::MediumLight => "🏼",
            Self::Medium => "🏽",
            Self::MediumDark => "🏾",
            Self::Dark => "🏿",
        }
    }

    fn to_emojis(self) -> emojis::SkinTone {
        match self {
            Self::Default => emojis::SkinTone::Default,
            Self::Light => emojis::SkinTone::Light,
            Self::MediumLight => emojis::SkinTone::MediumLight,
            Self::Medium => emojis::SkinTone::Medium,
            Self::MediumDark => emojis::SkinTone::MediumDark,
            Self::Dark => emojis::SkinTone::Dark,
        }
    }
}

fn leak_shortcodes(emoji: &'static emojis::Emoji) -> &'static [&'static str] {
    let owned: Vec<&'static str> = emoji
        .shortcodes()
        .map(|s| Box::leak(s.to_owned().into_boxed_str()) as &'static str)
        .collect();
    Box::leak(owned.into_boxed_slice())
}

fn build_entries() -> Vec<EmojiEntry> {
    emojis::iter()
        .map(|emoji| EmojiEntry {
            glyph: emoji.as_str(),
            name: emoji.name(),
            shortcodes: leak_shortcodes(emoji),
            keywords: &[],
            category: EmojiCategory::from_group(emoji.group()),
        })
        .collect()
}

fn entries() -> &'static [EmojiEntry] {
    static CATALOG: OnceLock<Vec<EmojiEntry>> = OnceLock::new();
    CATALOG.get_or_init(build_entries)
}

fn alias_glyph(alias: &str) -> Option<&'static str> {
    SIGNAL_ALIASES
        .iter()
        .find(|(name, _)| *name == alias)
        .map(|(_, glyph)| *glyph)
}

fn alias_matches(query: &str) -> Option<&'static str> {
    SIGNAL_ALIASES
        .iter()
        .find(|(name, _)| *name == query || name.contains(query))
        .map(|(_, glyph)| *glyph)
}

#[derive(Debug, Clone, Default)]
pub struct EmojiCatalog {
    recent: Vec<String>,
}

impl EmojiCatalog {
    pub fn new() -> Self {
        Self { recent: Vec::new() }
    }

    pub fn all(&self) -> &'static [EmojiEntry] {
        entries()
    }

    pub fn quick_reactions(&self) -> &'static [&'static str] {
        QUICK_REACTIONS
    }

    pub fn by_category(&self, category: EmojiCategory) -> Vec<&'static EmojiEntry> {
        entries()
            .iter()
            .filter(|e| e.category == category)
            .collect()
    }

    pub fn search(&self, query: &str) -> Vec<&'static EmojiEntry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return entries().iter().collect();
        }
        let q_no_colons = q.trim_matches(':');
        let alias_target = alias_matches(q_no_colons);

        entries()
            .iter()
            .filter(|entry| {
                entry.glyph == q
                    || alias_target == Some(entry.glyph)
                    || entry.name.to_lowercase().contains(q_no_colons)
                    || entry.shortcodes.iter().any(|s| {
                        s.eq_ignore_ascii_case(q_no_colons)
                            || s.to_lowercase().contains(q_no_colons)
                    })
                    || entry
                        .keywords
                        .iter()
                        .any(|k| k.to_lowercase().contains(q_no_colons))
            })
            .collect()
    }

    pub fn find_by_shortcode(&self, shortcode: &str) -> Option<&'static EmojiEntry> {
        let target = shortcode.trim().to_lowercase();
        let target_no_colons = target.trim_matches(':');
        let direct = entries().iter().find(|entry| {
            entry
                .shortcodes
                .iter()
                .any(|s| s.eq_ignore_ascii_case(target_no_colons))
        });
        if direct.is_some() {
            return direct;
        }
        let glyph = alias_glyph(target_no_colons)?;
        entries().iter().find(|entry| entry.glyph == glyph)
    }

    pub fn apply_skin_tone(&self, glyph: &str, tone: SkinTone) -> String {
        emojis::get(glyph)
            .and_then(|emoji| emoji.with_skin_tone(tone.to_emojis()))
            .map(|emoji| emoji.as_str().to_owned())
            .unwrap_or_else(|| glyph.to_owned())
    }

    pub fn record_recent(&mut self, glyph: &str) {
        if glyph.is_empty() {
            return;
        }
        self.recent.retain(|existing| existing != glyph);
        self.recent.insert(0, glyph.to_owned());
        self.recent.truncate(24);
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }
}

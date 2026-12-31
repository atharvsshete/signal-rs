use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EmojiCategory {
    Smileys,
    Gestures,
    Hearts,
    Objects,
    Nature,
    Food,
    Symbols,
}

impl EmojiCategory {
    pub const ALL: &'static [EmojiCategory] = &[
        EmojiCategory::Smileys,
        EmojiCategory::Gestures,
        EmojiCategory::Hearts,
        EmojiCategory::Objects,
        EmojiCategory::Nature,
        EmojiCategory::Food,
        EmojiCategory::Symbols,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Smileys => "Smileys",
            Self::Gestures => "Gestures",
            Self::Hearts => "Hearts",
            Self::Objects => "Objects",
            Self::Nature => "Nature",
            Self::Food => "Food",
            Self::Symbols => "Symbols",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Smileys => "😀",
            Self::Gestures => "👍",
            Self::Hearts => "❤️",
            Self::Objects => "🔒",
            Self::Nature => "🌙",
            Self::Food => "☕",
            Self::Symbols => "✨",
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

const BUILTIN_EMOJIS: &[EmojiEntry] = &[
    // Smileys
    EmojiEntry {
        glyph: "😀",
        name: "grinning face",
        shortcodes: &[":grinning:", ":smile:"],
        keywords: &["happy", "joy", "grin"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "😂",
        name: "face with tears of joy",
        shortcodes: &[":joy:", ":lol:"],
        keywords: &["laugh", "funny", "haha", "tears"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "🥹",
        name: "face holding back tears",
        shortcodes: &[":holding_back_tears:", ":touched:"],
        keywords: &["emotional", "aww", "grateful"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "😎",
        name: "smiling face with sunglasses",
        shortcodes: &[":sunglasses:", ":cool:"],
        keywords: &["chill", "shades", "awesome"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "🤔",
        name: "thinking face",
        shortcodes: &[":thinking:", ":hmm:"],
        keywords: &["wonder", "idea", "question"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "😮",
        name: "face with open mouth",
        shortcodes: &[":open_mouth:", ":wow:"],
        keywords: &["surprised", "shock", "omg"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "😢",
        name: "crying face",
        shortcodes: &[":cry:", ":sad:"],
        keywords: &["tear", "unhappy", "sorry"],
        category: EmojiCategory::Smileys,
    },
    EmojiEntry {
        glyph: "🥳",
        name: "partying face",
        shortcodes: &[":partying_face:", ":party:"],
        keywords: &["celebrate", "congrats", "birthday"],
        category: EmojiCategory::Smileys,
    },
    // Gestures
    EmojiEntry {
        glyph: "👍",
        name: "thumbs up",
        shortcodes: &[":+1:", ":thumbsup:", ":ok:"],
        keywords: &["approve", "yes", "agree", "like"],
        category: EmojiCategory::Gestures,
    },
    EmojiEntry {
        glyph: "👎",
        name: "thumbs down",
        shortcodes: &[":-1:", ":thumbsdown:"],
        keywords: &["disapprove", "no", "dislike"],
        category: EmojiCategory::Gestures,
    },
    EmojiEntry {
        glyph: "🙏",
        name: "folded hands",
        shortcodes: &[":pray:", ":thanks:"],
        keywords: &["please", "thank you", "grateful"],
        category: EmojiCategory::Gestures,
    },
    EmojiEntry {
        glyph: "👏",
        name: "clapping hands",
        shortcodes: &[":clap:", ":applause:"],
        keywords: &["bravo", "well done", "congrats"],
        category: EmojiCategory::Gestures,
    },
    EmojiEntry {
        glyph: "👋",
        name: "waving hand",
        shortcodes: &[":wave:", ":hello:", ":hi:"],
        keywords: &["greet", "bye", "hey"],
        category: EmojiCategory::Gestures,
    },
    EmojiEntry {
        glyph: "🤝",
        name: "handshake",
        shortcodes: &[":handshake:", ":deal:"],
        keywords: &["agree", "partner", "trust"],
        category: EmojiCategory::Gestures,
    },
    // Hearts
    EmojiEntry {
        glyph: "❤️",
        name: "red heart",
        shortcodes: &[":heart:", ":red_heart:"],
        keywords: &["love", "like", "romance"],
        category: EmojiCategory::Hearts,
    },
    EmojiEntry {
        glyph: "💙",
        name: "blue heart",
        shortcodes: &[":blue_heart:", ":signal_heart:"],
        keywords: &["signal", "trust", "blue", "love"],
        category: EmojiCategory::Hearts,
    },
    EmojiEntry {
        glyph: "🖤",
        name: "black heart",
        shortcodes: &[":black_heart:", ":amoled_heart:"],
        keywords: &["dark", "amoled", "oled", "love"],
        category: EmojiCategory::Hearts,
    },
    EmojiEntry {
        glyph: "🔥",
        name: "fire",
        shortcodes: &[":fire:", ":lit:"],
        keywords: &["hot", "fast", "awesome", "flame"],
        category: EmojiCategory::Hearts,
    },
    EmojiEntry {
        glyph: "💯",
        name: "hundred points",
        shortcodes: &[":100:", ":hundred:"],
        keywords: &["perfect", "agree", "facts"],
        category: EmojiCategory::Hearts,
    },
    // Objects
    EmojiEntry {
        glyph: "🔒",
        name: "locked",
        shortcodes: &[":lock:", ":encrypted:"],
        keywords: &["privacy", "security", "e2ee", "signal"],
        category: EmojiCategory::Objects,
    },
    EmojiEntry {
        glyph: "🛡️",
        name: "shield",
        shortcodes: &[":shield:", ":secure:"],
        keywords: &["protect", "privacy", "safety"],
        category: EmojiCategory::Objects,
    },
    EmojiEntry {
        glyph: "📷",
        name: "camera",
        shortcodes: &[":camera:", ":photo:"],
        keywords: &["picture", "image", "snap"],
        category: EmojiCategory::Objects,
    },
    EmojiEntry {
        glyph: "🚀",
        name: "rocket",
        shortcodes: &[":rocket:", ":ship:"],
        keywords: &["launch", "fast", "rust", "speed"],
        category: EmojiCategory::Objects,
    },
    EmojiEntry {
        glyph: "💻",
        name: "laptop",
        shortcodes: &[":laptop:", ":dev:"],
        keywords: &["code", "computer", "rust", "desktop"],
        category: EmojiCategory::Objects,
    },
    // Nature
    EmojiEntry {
        glyph: "🌙",
        name: "crescent moon",
        shortcodes: &[":moon:", ":night:"],
        keywords: &["dark", "amoled", "sleep", "midnight"],
        category: EmojiCategory::Nature,
    },
    EmojiEntry {
        glyph: "🦀",
        name: "crab",
        shortcodes: &[":crab:", ":rust:"],
        keywords: &["ferris", "rustlang", "fast"],
        category: EmojiCategory::Nature,
    },
    EmojiEntry {
        glyph: "🐈‍⬛",
        name: "black cat",
        shortcodes: &[":black_cat:", ":cat:"],
        keywords: &["kitty", "midnight", "amoled"],
        category: EmojiCategory::Nature,
    },
    EmojiEntry {
        glyph: "⚡",
        name: "high voltage",
        shortcodes: &[":zap:", ":fast:"],
        keywords: &["lightning", "speed", "gpu", "energy"],
        category: EmojiCategory::Nature,
    },
    // Food
    EmojiEntry {
        glyph: "☕",
        name: "hot beverage",
        shortcodes: &[":coffee:", ":espresso:"],
        keywords: &["morning", "caffeine", "drink"],
        category: EmojiCategory::Food,
    },
    EmojiEntry {
        glyph: "🍕",
        name: "pizza",
        shortcodes: &[":pizza:"],
        keywords: &["food", "dinner", "slice"],
        category: EmojiCategory::Food,
    },
    EmojiEntry {
        glyph: "🍜",
        name: "steaming bowl",
        shortcodes: &[":ramen:", ":noodles:"],
        keywords: &["food", "soup", "lunch"],
        category: EmojiCategory::Food,
    },
    // Symbols
    EmojiEntry {
        glyph: "✨",
        name: "sparkles",
        shortcodes: &[":sparkles:", ":shine:"],
        keywords: &["clean", "polish", "magic", "new"],
        category: EmojiCategory::Symbols,
    },
    EmojiEntry {
        glyph: "✅",
        name: "check mark button",
        shortcodes: &[":white_check_mark:", ":done:"],
        keywords: &["pass", "verified", "ok", "green"],
        category: EmojiCategory::Symbols,
    },
    EmojiEntry {
        glyph: "🎉",
        name: "party popper",
        shortcodes: &[":tada:", ":celebrate:"],
        keywords: &["release", "launch", "congrats"],
        category: EmojiCategory::Symbols,
    },
    EmojiEntry {
        glyph: "🔔",
        name: "bell",
        shortcodes: &[":bell:", ":notify:"],
        keywords: &["alert", "notification", "ping"],
        category: EmojiCategory::Symbols,
    },
];

#[derive(Debug, Clone, Default)]
pub struct EmojiCatalog;

impl EmojiCatalog {
    pub fn new() -> Self {
        Self
    }

    pub fn all(&self) -> &'static [EmojiEntry] {
        BUILTIN_EMOJIS
    }

    pub fn quick_reactions(&self) -> &'static [&'static str] {
        QUICK_REACTIONS
    }

    pub fn by_category(&self, category: EmojiCategory) -> Vec<&'static EmojiEntry> {
        BUILTIN_EMOJIS
            .iter()
            .filter(|e| e.category == category)
            .collect()
    }

    pub fn search(&self, query: &str) -> Vec<&'static EmojiEntry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return BUILTIN_EMOJIS.iter().collect();
        }
        let q_no_colons = q.trim_matches(':');

        BUILTIN_EMOJIS
            .iter()
            .filter(|entry| {
                entry.glyph == q
                    || entry.name.to_lowercase().contains(q_no_colons)
                    || entry.shortcodes.iter().any(|s| {
                        s.to_lowercase().contains(&q) || s.trim_matches(':').contains(q_no_colons)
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
        BUILTIN_EMOJIS.iter().find(|entry| {
            entry.shortcodes.iter().any(|s| {
                s.eq_ignore_ascii_case(&target)
                    || s.trim_matches(':')
                        .eq_ignore_ascii_case(target.trim_matches(':'))
            })
        })
    }
}

//! Caption style and clip branding.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn hex(&self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.0, self.1, self.2)
    }
    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        let h: String = if h.len() == 3 { h.chars().flat_map(|c| [c, c]).collect() } else { h.to_string() };
        if h.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(&h, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }
    pub fn mix(a: Rgb, b: Rgb, k: f64) -> Rgb {
        if k <= 0.0 {
            return a;
        }
        if k >= 1.0 {
            return b;
        }
        let l = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * k).round() as u8;
        Rgb(l(a.0, b.0), l(a.1, b.1), l(a.2, b.2))
    }
    pub const WHITE: Rgb = Rgb(255, 255, 255);
    pub const BLACK: Rgb = Rgb(0, 0, 0);
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}
impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom("kolor"))
    }
}

/// Default caption colours: box behind the spoken word, highlight, soft highlight, karaoke fill.
pub const CAPTION_BOX: Rgb = Rgb(0xE0, 0x4F, 0x55);
pub const CAPTION_RED: Rgb = Rgb(0xFF, 0x5A, 0x5F);
pub const CAPTION_PEACH: Rgb = Rgb(0xFF, 0xB4, 0xA8);
pub const CAPTION_CREAM: Rgb = Rgb(0xFF, 0xE1, 0xC8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Preset {
    Pop,
    #[default]
    Box,
    Wordpop,
    Karaoke,
    Bounce,
    Clean,
}

impl Preset {
    pub const ALL: [Preset; 6] = [Preset::Box, Preset::Pop, Preset::Wordpop, Preset::Karaoke, Preset::Bounce, Preset::Clean];
    pub fn label(self) -> &'static str {
        match self {
            Preset::Pop => "Pop",
            Preset::Box => t!("Ramka", "Box"),
            Preset::Wordpop => t!("Słowo po słowie", "Word by word"),
            Preset::Karaoke => "Karaoke",
            Preset::Bounce => t!("Podskok", "Bounce"),
            Preset::Clean => t!("Czysty", "Clean"),
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Preset::Pop => t!("Napis wyskakuje, mówione słowo świeci kolorem", "Caption pops in, the spoken word lights up"),
            Preset::Box => t!("Kolorowa ramka płynnie przeskakuje między słowami", "A colored box glides from word to word"),
            Preset::Wordpop => t!("Słowa pojawiają się dokładnie wtedy, gdy padają", "Words appear exactly when they are spoken"),
            Preset::Karaoke => t!("Kolor wlewa się w słowa w tempie mowy", "Color fills the words at the pace of speech"),
            Preset::Bounce => t!("Mówione słowo podskakuje", "The spoken word bounces"),
            Preset::Clean => t!("Bez obrysu, miękki cień, niewypowiedziane słowa przygaszone", "No outline, soft shadow, upcoming words dimmed"),
        }
    }
    pub fn in_dur(self) -> f64 {
        match self {
            Preset::Pop => 0.22,
            Preset::Box => 0.18,
            Preset::Wordpop => 0.05,
            _ => 0.2,
        }
    }
    pub fn continuous(self) -> bool {
        self == Preset::Karaoke
    }
    /// Default style settings (like `defaults` in the original).
    pub fn apply_defaults(self, s: &mut Style) {
        match self {
            Preset::Pop => {
                s.highlight = CAPTION_RED;
                s.stroke_width = 0.16;
                s.shadow = 0.55;
                s.uppercase = true;
            }
            Preset::Box => {
                s.box_color = CAPTION_BOX;
                s.color = Rgb::WHITE;
                s.highlight = Rgb::WHITE;
                s.stroke_width = 0.1;
                s.shadow = 0.4;
                s.uppercase = true;
            }
            Preset::Wordpop => {
                s.highlight = CAPTION_PEACH;
                s.stroke_width = 0.16;
                s.shadow = 0.55;
                s.uppercase = true;
            }
            Preset::Karaoke => {
                s.highlight = CAPTION_CREAM;
                s.stroke_width = 0.15;
                s.shadow = 0.5;
                s.uppercase = true;
            }
            Preset::Bounce => {
                s.highlight = CAPTION_RED;
                s.stroke_width = 0.16;
                s.shadow = 0.55;
                s.uppercase = true;
            }
            Preset::Clean => {
                s.font = "Jost800".into();
                s.uppercase = false;
                s.stroke_width = 0.0;
                s.shadow = 0.75;
                s.highlight = Rgb::WHITE;
                s.size = 0.07;
            }
        }
        s.preset = self;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Emph {
    pub color: Rgb,
    pub highlight: Rgb,
    pub scale: f64,
    /// empty = same as the main one
    pub font: String,
}

impl Default for Emph {
    fn default() -> Self {
        Emph { color: CAPTION_RED, highlight: CAPTION_RED, scale: 1.35, font: String::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogoPos {
    #[default]
    Pg,
    Lg,
    Pd,
    Ld,
}

impl LogoPos {
    pub const ALL: [LogoPos; 4] = [LogoPos::Pg, LogoPos::Lg, LogoPos::Pd, LogoPos::Ld];
    pub fn label(self) -> &'static str {
        match self {
            LogoPos::Pg => t!("Prawy górny róg", "Top right"),
            LogoPos::Lg => t!("Lewy górny róg", "Top left"),
            LogoPos::Pd => t!("Prawy dolny róg", "Bottom right"),
            LogoPos::Ld => t!("Lewy dolny róg", "Bottom left"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Style {
    pub preset: Preset,
    pub font: String,
    /// font size as a fraction of the video width
    pub size: f64,
    pub uppercase: bool,
    pub color: Rgb,
    pub highlight: Rgb,
    pub stroke: Rgb,
    /// stroke width as a fraction of the font size
    pub stroke_width: f64,
    pub shadow: f64,
    pub box_color: Rgb,
    /// box without slant, only the top-left corner rounded (tab corner)
    pub marka: bool,
    pub logo: bool,
    pub logo_pos: LogoPos,
    pub outro: bool,
    pub x: f64,
    pub y: f64,
    pub max_width: f64,
    pub line_height: f64,
    /// caption offset relative to the audio [s]
    pub offset: f64,
    pub max_words: usize,
    pub max_chars: usize,
    pub emph: Emph,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            preset: Preset::Box,
            font: "Jost800".into(),
            size: 0.082,
            uppercase: true,
            color: Rgb::WHITE,
            highlight: Rgb::WHITE,
            stroke: Rgb::BLACK,
            stroke_width: 0.1,
            shadow: 0.4,
            box_color: CAPTION_BOX,
            marka: true,
            logo: false,
            logo_pos: LogoPos::Pg,
            outro: false,
            x: 0.5,
            y: 0.72,
            max_width: 0.84,
            line_height: 1.06,
            offset: 0.0,
            max_words: 3,
            max_chars: 18,
            emph: Emph::default(),
        }
    }
}

impl Style {
    pub fn group_options(&self) -> super::captions::GroupOptions {
        super::captions::GroupOptions { max_words: self.max_words, max_chars: self.max_chars, ..Default::default() }
    }
}

/// Logo rectangle in a W×H frame: width `size` × the frame's shorter side, image aspect ratio `aspect` (h/w).
pub fn logo_rect(w: f64, h: f64, pos: LogoPos, size: f64, aspect: f64) -> (f64, f64, f64, f64) {
    let portrait = h > w;
    let short = w.min(h);
    let lw = (short * size).round();
    let lh = (lw * aspect).round();
    let side = (short * 48.0 / 1080.0).round();
    let top = (if portrait { h * (110.0 / 1920.0) } else { side }).round();
    let bottom = (if portrait { h * 0.12 } else { side }).round();
    let (right, upper) = match pos {
        LogoPos::Pg => (true, true),
        LogoPos::Lg => (false, true),
        LogoPos::Pd => (true, false),
        LogoPos::Ld => (false, false),
    };
    (if right { w - side - lw } else { side }, if upper { top } else { h - bottom - lh }, lw, lh)
}

pub const LOGO_ASPECT: f64 = 120.0 / 167.6;

//! Caption fonts: built-in TTF, shaping (rustybuzz) and word paths (tiny-skia) with a cache.

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use tiny_skia::{Path, PathBuilder, Transform};

pub struct FontDef {
    pub id: &'static str,
    pub label: &'static str,
    pub data: &'static [u8],
}

macro_rules! font {
    ($id:literal, $label:literal, $file:literal) => {
        FontDef { id: $id, label: $label, data: include_bytes!(concat!("../../assets/fonts/", $file)) }
    };
}

pub static FONT_DEFS: [FontDef; 13] = [
    font!("Jost800", "Jost ExtraBold", "Jost-800.ttf"),
    font!("Jost700", "Jost Bold", "Jost-700.ttf"),
    font!("TikTokSans900", "TikTok Sans Black", "TikTokSans-900.ttf"),
    font!("TikTokSans800", "TikTok Sans ExtraBold", "TikTokSans-800.ttf"),
    font!("Montserrat900", "Montserrat Black", "Montserrat-900.ttf"),
    font!("Montserrat800", "Montserrat ExtraBold", "Montserrat-800.ttf"),
    font!("Poppins800", "Poppins ExtraBold", "Poppins-800.ttf"),
    font!("Inter900", "Inter Black", "Inter-900.ttf"),
    font!("Rubik900", "Rubik Black", "Rubik-900.ttf"),
    font!("ArchivoBlack", "Archivo Black", "ArchivoBlack-400.ttf"),
    font!("Anton", "Anton", "Anton-400.ttf"),
    font!("BebasNeue", "Bebas Neue", "BebasNeue-400.ttf"),
    font!("Bangers", "Bangers", "Bangers-400.ttf"),
];

/// A word in em units (1.0 = font size), y axis down, em centre at y = 0 (textBaseline: middle).
pub struct WordShape {
    pub path: Option<Path>,
    pub advance: f32,
}

struct Face {
    face: rustybuzz::Face<'static>,
    upem: f32,
    /// baseline offset from the em centre (in em)
    baseline: f32,
    space: f32,
}

pub struct Fonts {
    faces: Vec<Face>,
    words: RwLock<HashMap<(usize, String), Arc<WordShape>>>,
}

pub static FONTS: LazyLock<Fonts> = LazyLock::new(Fonts::load);

struct Outline(PathBuilder);
impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, -y1, x, -y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, -y1, x2, -y2, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Fonts {
    fn load() -> Self {
        let faces = FONT_DEFS
            .iter()
            .map(|d| {
                let face = rustybuzz::Face::from_slice(d.data, 0).expect("krój");
                let upem = face.units_per_em() as f32;
                let asc = face.ascender() as f32 / upem;
                let desc = face.descender() as f32 / upem; // negative
                let space = face.glyph_index(' ').and_then(|g| face.glyph_hor_advance(g)).map(|a| a as f32 / upem).unwrap_or(0.25);
                Face { face, upem, baseline: (asc + desc) / 2.0, space }
            })
            .collect();
        Fonts { faces, words: RwLock::new(HashMap::new()) }
    }

    pub fn index(&self, id: &str) -> usize {
        FONT_DEFS.iter().position(|d| d.id == id).unwrap_or(0)
    }

    pub fn space(&self, font: usize) -> f32 {
        self.faces[font].space
    }

    pub fn word(&self, font: usize, text: &str) -> Arc<WordShape> {
        if let Some(w) = self.words.read().get(&(font, text.to_string())) {
            return w.clone();
        }
        let f = &self.faces[font];
        let mut buf = rustybuzz::UnicodeBuffer::new();
        buf.push_str(text);
        let out = rustybuzz::shape(&f.face, &[], buf);
        let mut pb = PathBuilder::new();
        let mut x = 0.0f32;
        let s = 1.0 / f.upem;
        for (info, pos) in out.glyph_infos().iter().zip(out.glyph_positions()) {
            let mut o = Outline(PathBuilder::new());
            if f.face.outline_glyph(ttf_parser::GlyphId(info.glyph_id as u16), &mut o).is_some() {
                if let Some(p) = o.0.finish() {
                    let ts = Transform::from_row(s, 0.0, 0.0, s, (x + pos.x_offset as f32) * s, f.baseline - pos.y_offset as f32 * s);
                    if let Some(p) = p.transform(ts) {
                        pb.push_path(&p);
                    }
                }
            }
            x += pos.x_advance as f32;
        }
        let shape = Arc::new(WordShape { path: pb.finish(), advance: x * s });
        let mut map = self.words.write();
        if map.len() > 20_000 {
            map.clear();
        }
        map.insert((font, text.to_string()), shape.clone());
        shape
    }
}

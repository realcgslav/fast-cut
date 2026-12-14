//! Look of V2 overlays and framing of V1 clips: one source of geometry and animation for preview and export.

use serde::{Deserialize, Serialize};

pub const ANIM_DUR: f64 = 0.35;
pub const ZOOM_DEFAULT: f64 = 1.12;
const SLIDE: f64 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    Karta,
    Pol1,
    Pol2,
    Rog,
    #[default]
    Pelny,
}

impl Layout {
    pub const ALL: [Layout; 5] = [Layout::Karta, Layout::Pol1, Layout::Pol2, Layout::Rog, Layout::Pelny];
    pub fn name(self, landscape: bool) -> &'static str {
        match self {
            Layout::Karta => t!("Karta", "Card"),
            Layout::Pol1 => {
                if landscape {
                    t!("Lewa połowa", "Left half")
                } else {
                    t!("Górna połowa", "Top half")
                }
            }
            Layout::Pol2 => {
                if landscape {
                    t!("Prawa połowa", "Right half")
                } else {
                    t!("Dolna połowa", "Bottom half")
                }
            }
            Layout::Rog => t!("W rogu", "Corner"),
            Layout::Pelny => t!("Pełny ekran", "Full screen"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    #[default]
    Brak,
    Pojaw,
    Wjazd,
    Wyskok,
}
impl Entry {
    pub const ALL: [Entry; 4] = [Entry::Brak, Entry::Pojaw, Entry::Wjazd, Entry::Wyskok];
    pub fn name(self) -> &'static str {
        match self {
            Entry::Brak => t!("Bez animacji", "None"),
            Entry::Pojaw => t!("Pojawienie", "Fade in"),
            Entry::Wjazd => t!("Wjazd", "Slide in"),
            Entry::Wyskok => t!("Wyskok", "Pop in"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Exit {
    #[default]
    Brak,
    Znik,
    Zjazd,
}
impl Exit {
    pub const ALL: [Exit; 3] = [Exit::Brak, Exit::Znik, Exit::Zjazd];
    pub fn name(self) -> &'static str {
        match self {
            Exit::Brak => t!("Bez animacji", "None"),
            Exit::Znik => t!("Zniknięcie", "Fade out"),
            Exit::Zjazd => t!("Zjazd", "Slide out"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    #[default]
    Wypelnij,
    Zmiesc,
}
impl Fit {
    pub fn name(self) -> &'static str {
        match self {
            Fit::Wypelnij => t!("Wypełnij kadr", "Fill frame"),
            Fit::Zmiesc => t!("Zmieść w kadrze", "Fit in frame"),
        }
    }
}

/// Overlay look.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub uklad: Layout,
    pub s: f64,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub cien: bool,
    pub wejscie: Entry,
    pub wyjscie: Exit,
    pub najazd: bool,
}

impl Default for Look {
    fn default() -> Self {
        Self::preset(Layout::Pelny)
    }
}

impl Look {
    pub fn preset(u: Layout) -> Self {
        let (cien, wejscie, wyjscie) = match u {
            Layout::Karta => (true, Entry::Wyskok, Exit::Znik),
            Layout::Pol1 | Layout::Pol2 => (false, Entry::Wjazd, Exit::Zjazd),
            Layout::Rog => (true, Entry::Pojaw, Exit::Znik),
            Layout::Pelny => (false, Entry::Brak, Exit::Brak),
        };
        Look { uklad: u, s: 1.0, x: 0.0, y: 0.0, r: 0.0, cien, wejscie, wyjscie, najazd: false }
    }
    pub fn default_for(image: bool) -> Self {
        Self::preset(if image { Layout::Karta } else { Layout::Pelny })
    }
    pub fn clean(mut self) -> Self {
        self.s = self.s.clamp(0.2, 4.0);
        self.x = self.x.clamp(-1.0, 1.0);
        self.y = self.y.clamp(-1.0, 1.0);
        self.r = self.r.clamp(-180.0, 180.0);
        self
    }
    /// Legacy full screen without animation (simpler export path).
    pub fn is_simple(&self) -> bool {
        self.uklad == Layout::Pelny
            && self.s == 1.0
            && self.x == 0.0
            && self.y == 0.0
            && self.r == 0.0
            && self.wejscie == Entry::Brak
            && self.wyjscie == Exit::Brak
            && !self.najazd
    }
}

/// V1 clip framing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tf {
    pub s: f64,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    #[serde(default)]
    pub dop: Fit,
}

impl Default for Tf {
    fn default() -> Self {
        Tf { s: 1.0, x: 0.0, y: 0.0, r: 0.0, dop: Fit::Wypelnij }
    }
}

impl Tf {
    pub fn clean(self) -> Option<Tf> {
        let t = Tf { s: self.s.clamp(0.3, 4.0), x: self.x.clamp(-1.0, 1.0), y: self.y.clamp(-1.0, 1.0), r: self.r.clamp(-180.0, 180.0), dop: self.dop };
        if t == Tf::default() { None } else { Some(t) }
    }
}

pub fn even(v: f64) -> f64 {
    ((v / 2.0).round() * 2.0).max(2.0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// the box has the file's aspect ratio
    Exact,
    /// file cropped to the box (object-fit: cover)
    Cover,
    /// whole image over a blurred copy of itself (full screen)
    Backdrop,
}

#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub dy: f64,
    pub blur: f64,
    pub alpha: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BoxGeo {
    pub cx: f64,
    pub cy: f64,
    pub w: f64,
    pub h: f64,
    pub r: f64,
    pub fill: Fill,
    pub corner: f64,
    pub shadow: Option<Shadow>,
    pub axis_x: bool,
    pub dir: f64,
}

/// Overlay box in a W×H frame for an mw×mh file.
pub fn box_geo(w_: f64, h_: f64, mw: f64, mh: f64, look: &Look, image: bool) -> BoxGeo {
    let w = look.clean();
    let landscape = w_ > h_;
    let short = w_.min(h_);
    let (mut bw, mut bh): (f64, f64);
    let (mut cx, mut cy, mut fill) = (w_ / 2.0, h_ / 2.0, Fill::Exact);
    match w.uklad {
        Layout::Karta | Layout::Rog => {
            let k = if w.uklad == Layout::Karta { (0.86 * w_ / mw).min(0.78 * h_ / mh) } else { (0.4 * w_ / mw).min(0.3 * h_ / mh) };
            bw = mw * k;
            bh = mh * k;
            if w.uklad == Layout::Rog {
                let m = 0.05 * short;
                cx = m + bw / 2.0;
                cy = m + 0.04 * h_ + bh / 2.0;
            }
        }
        Layout::Pol1 | Layout::Pol2 => {
            bw = if landscape { w_ / 2.0 } else { w_ };
            bh = if landscape { h_ } else { h_ / 2.0 };
            let second = w.uklad == Layout::Pol2;
            cx = if landscape { if second { w_ * 0.75 } else { w_ * 0.25 } } else { w_ / 2.0 };
            cy = if landscape {
                h_ / 2.0
            } else if second {
                h_ * 0.75
            } else {
                h_ * 0.25
            };
            fill = Fill::Cover;
        }
        Layout::Pelny => {
            bw = w_;
            bh = h_;
            fill = if image { Fill::Backdrop } else { Fill::Cover };
        }
    }
    bw = even(bw * w.s);
    bh = even(bh * w.s);
    let rounded = matches!(w.uklad, Layout::Karta | Layout::Rog);
    BoxGeo {
        cx: cx + w.x * w_,
        cy: cy + w.y * h_,
        w: bw,
        h: bh,
        r: w.r,
        fill,
        corner: if rounded { (0.1 * bw.min(bh)).round() } else { 0.0 },
        shadow: (w.cien && w.uklad != Layout::Pelny).then(|| Shadow { dy: (0.012 * short).round(), blur: (0.045 * short).round(), alpha: 0.42 }),
        axis_x: landscape && matches!(w.uklad, Layout::Pol1 | Layout::Pol2),
        dir: if w.uklad == Layout::Pol1 { -1.0 } else { 1.0 },
    }
}

const C1: f64 = 1.70158;
const C3: f64 = C1 + 1.0;
fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}
pub fn ease_out(p: f64) -> f64 {
    1.0 - (1.0 - p).powi(3)
}
pub fn ease_back(p: f64) -> f64 {
    1.0 + C3 * (p - 1.0).powi(3) + C1 * (p - 1.0).powi(2)
}

#[derive(Clone, Copy, Debug)]
pub struct AnimState {
    pub alpha: f64,
    pub dx: f64,
    pub dy: f64,
    pub k: f64,
}

/// Animation state `u` s after the overlay starts, with `v` s left until its end.
pub fn animate(look: &Look, u: f64, v: f64, w_: f64, h_: f64, b: &BoxGeo) -> AnimState {
    let d = ANIM_DUR;
    let (mut alpha, mut shift, mut k) = (1.0, 0.0, 1.0);
    let dist = SLIDE * if b.axis_x { w_ } else { h_ } * b.dir;
    match look.wejscie {
        Entry::Pojaw => alpha *= clamp01(u / d),
        Entry::Wjazd => {
            alpha *= clamp01(u / (d / 2.0));
            shift += (1.0 - ease_out(clamp01(u / d))) * dist;
        }
        Entry::Wyskok => {
            alpha *= clamp01(u / (d / 2.0));
            k *= 0.85 + 0.15 * ease_back(clamp01(u / d));
        }
        Entry::Brak => {}
    }
    match look.wyjscie {
        Exit::Znik => alpha *= clamp01(v / d),
        Exit::Zjazd => {
            alpha *= clamp01(v / (d / 2.0));
            shift += (1.0 - ease_out(clamp01(v / d))) * dist;
        }
        Exit::Brak => {}
    }
    if look.najazd {
        k *= 1.0 + 0.06 * clamp01(u / (u + v).max(0.01));
    }
    AnimState { alpha, dx: if b.axis_x { shift } else { 0.0 }, dy: if b.axis_x { 0.0 } else { shift }, k }
}

/// The same curves as FFmpeg expressions (the filter's `t` = output time).
pub struct Exprs {
    pub shift: String,
    pub k: String,
    pub fade_in: f64,
    pub fade_out: f64,
    pub moves: bool,
    pub scales: bool,
}

pub fn exprs(look: &Look, start: f64, len: f64, w_: f64, h_: f64, b: &BoxGeo) -> Exprs {
    let d = ANIM_DUR;
    let f = |n: f64| format!("{n:.6}");
    let u = format!("(t-{})", f(start));
    let v = format!("({}-t)", f(start + len));
    let p = |x: &str, dd: f64| format!("clip({x}/{},0,1)", f(dd));
    let out = |x: &str| format!("(1-pow(1-{x},3))");
    let back = |x: &str| format!("(1+{C3}*pow({x}-1,3)+{C1}*pow({x}-1,2))");
    let dist = SLIDE * if b.axis_x { w_ } else { h_ } * b.dir;
    let mut shift = vec![];
    let mut k = vec![];
    if look.wejscie == Entry::Wjazd {
        shift.push(format!("(1-{})*{}", out(&p(&u, d)), f(dist)));
    }
    if look.wyjscie == Exit::Zjazd {
        shift.push(format!("(1-{})*{}", out(&p(&v, d)), f(dist)));
    }
    if look.wejscie == Entry::Wyskok {
        k.push(format!("(0.85+0.15*{})", back(&p(&u, d))));
    }
    if look.najazd {
        k.push(format!("(1+0.06*{})", p(&u, len)));
    }
    let fade_in = match look.wejscie {
        Entry::Pojaw => d,
        Entry::Wjazd | Entry::Wyskok => d / 2.0,
        Entry::Brak => 0.0,
    };
    let fade_out = match look.wyjscie {
        Exit::Znik => d,
        Exit::Zjazd => d / 2.0,
        Exit::Brak => 0.0,
    };
    Exprs {
        moves: !shift.is_empty(),
        scales: !k.is_empty(),
        shift: if shift.is_empty() { "0".into() } else { shift.join("+") },
        k: if k.is_empty() { "1".into() } else { k.join("*") },
        fade_in,
        fade_out,
    }
}

/// V1 clip framing: image size of an mw×mh file in a W×H frame, centre offset (px) and rotation.
pub struct ClipFrame {
    pub w: f64,
    pub h: f64,
    pub dx: f64,
    pub dy: f64,
    pub r: f64,
}

pub fn clip_frame(w_: f64, h_: f64, mw: f64, mh: f64, tf: Option<&Tf>) -> ClipFrame {
    let t = tf.copied().unwrap_or_default();
    let k = if t.dop == Fit::Zmiesc { (w_ / mw).min(h_ / mh) } else { (w_ / mw).max(h_ / mh) } * t.s;
    ClipFrame { w: even(mw * k), h: even(mh * k), dx: t.x * w_, dy: t.y * h_, r: t.r }
}

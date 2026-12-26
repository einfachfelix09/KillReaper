//! Kill-Erkennung nur aus dem Bild: GTA-Kill-X, Zeno-Killdot (Crosshair-Menü) und Kill-Meldung.
use crate::config::{Config, Look};
use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// Ausschnitt, der aus der Aufnahme geholt wird (relativ): deckt Meldungen und Bildmitte ab.
pub const REGION: [f64; 4] = [0.0, 0.17, 0.64, 0.76];
const NOTIFY: [f64; 4] = [0.0, 0.17, 0.24, 0.58];
const DEATH: [f64; 4] = [0.36, 0.60, 0.64, 0.76];
pub const FPS: f64 = 10.0;
/// Meldung und Killdot innerhalb dieser Zeit = derselbe Kill.
const SAME_KILL_S: f64 = 6.0;

#[derive(Clone)]
pub struct Img {
    pub w: usize,
    pub h: usize,
    /// BGRA
    pub px: Vec<u8>,
}

impl Img {
    #[inline]
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.w + x) * 4;
        [self.px[i + 2], self.px[i + 1], self.px[i]]
    }

    fn crop(&self, x: usize, y: usize, w: usize, h: usize) -> Img {
        let (x, y) = (x.min(self.w), y.min(self.h));
        let (w, h) = (w.min(self.w - x), h.min(self.h - y));
        let mut px = Vec::with_capacity(w * h * 4);
        for r in y..y + h {
            let i = (r * self.w + x) * 4;
            px.extend_from_slice(&self.px[i..i + w * 4]);
        }
        Img { w, h, px }
    }

    fn resize(&self, w: usize, h: usize) -> Img {
        let src = image::RgbaImage::from_raw(self.w as u32, self.h as u32, self.px.clone()).unwrap();
        let filter = if w < self.w { image::imageops::FilterType::Triangle } else { image::imageops::FilterType::CatmullRom };
        Img { w, h, px: image::imageops::resize(&src, w as u32, h as u32, filter).into_raw() }
    }
}

/// Gerade Ausschnittmaße in Pixeln (x, y, w, h).
pub fn region_px(w: u32, h: u32) -> [usize; 4] {
    let even = |v: f64| (v as usize) & !1;
    let (x, y) = (even(REGION[0] * w as f64), even(REGION[1] * h as f64));
    [x, y, even(REGION[2] * w as f64) - x, even(REGION[3] * h as f64) - y]
}

// --- GTA-Kill-X ---------------------------------------------------------------------------

fn is_red([r, g, b]: [u8; 3]) -> bool {
    let (max, min) = (r.max(g).max(b) as i32, r.min(g).min(b) as i32);
    let d = max - min;
    if max <= 120 || d * 255 <= 100 * max || r as i32 != max {
        return false;
    }
    let hue = 30.0 * (g as f32 - b as f32) / d as f32;
    hue.abs() < 10.0
}

struct GtaX {
    w: usize,
    h: usize,
    mask: Vec<f32>,
    norm: f32,
}

impl GtaX {
    fn new() -> Self {
        let t = image::load_from_memory(include_bytes!("../assets/zenocity_killdot.png")).unwrap().to_rgb8();
        let mut mask: Vec<f32> = t.pixels().map(|p| if is_red(p.0) { 255.0 } else { 0.0 }).collect();
        let mean = mask.iter().sum::<f32>() / mask.len() as f32;
        mask.iter_mut().for_each(|v| *v -= mean);
        let norm = mask.iter().map(|v| v * v).sum::<f32>().sqrt();
        GtaX { w: t.width() as usize, h: t.height() as usize, mask, norm }
    }

    /// Bestes Ergebnis der normierten Korrelation rund um die Bildmitte (bei 720p).
    fn score(&self, center: &Img, full_h: usize) -> f32 {
        let f = 720.0 / full_h as f64;
        let img = if full_h > 720 {
            center.resize((center.w as f64 * f).round() as usize, (center.h as f64 * f).round() as usize)
        } else {
            center.clone()
        };
        if img.w < self.w * 3 || img.h < self.h * 3 {
            return 0.0;
        }
        let red: Vec<f32> = (0..img.w * img.h).map(|i| if is_red(img.at(i % img.w, i / img.w)) { 255.0 } else { 0.0 }).collect();
        let sum = |x0: usize, y0: usize, w: usize, h: usize| -> f32 { (y0..y0 + h).map(|y| red[y * img.w + x0..y * img.w + x0 + w].iter().sum::<f32>()).sum() };
        let (ex, ey) = ((img.w - self.w) / 2, (img.h - self.h) / 2);
        let tol = (self.w.max(self.h) / 2).max(3);
        let (mut best, mut pos) = (0.0f32, (ex, ey));
        for y in ey.saturating_sub(tol)..=(ey + tol).min(img.h - self.h) {
            for x in ex.saturating_sub(tol)..=(ex + tol).min(img.w - self.w) {
                let mean = sum(x, y, self.w, self.h) / (self.w * self.h) as f32;
                if mean == 0.0 {
                    continue;
                }
                let (mut dot, mut var) = (0.0, 0.0);
                for ty in 0..self.h {
                    for tx in 0..self.w {
                        let v = red[(y + ty) * img.w + x + tx] - mean;
                        dot += v * self.mask[ty * self.w + tx];
                        var += v * v;
                    }
                }
                let s = dot / (var.sqrt() * self.norm).max(1e-6);
                if s > best {
                    best = s;
                    pos = (x, y);
                }
            }
        }
        if best < 0.75 {
            let (x, y) = pos;
            let inner = sum(x, y, self.w, self.h);
            let (x0, y0) = (x.saturating_sub(self.w), y.saturating_sub(self.h));
            let outer = sum(x0, y0, (3 * self.w).min(img.w - x0), (3 * self.h).min(img.h - y0)) - inner;
            if outer > inner / 2.0 {
                return 0.0;
            }
        }
        best
    }
}

// --- Zeno-Killdot -------------------------------------------------------------------------

pub const COLORS: [[u8; 3]; 9] = [
    [255, 255, 255],
    [255, 43, 61],
    [43, 255, 102],
    [47, 139, 255],
    [255, 230, 43],
    [255, 147, 32],
    [255, 92, 192],
    [34, 240, 255],
    [195, 0, 255],
];

struct Dot {
    color: [u8; 3],
    fill: Vec<(i32, i32)>,
    ring: Vec<(i32, i32)>,
}

/// Dieselbe Geometrie wie `crossSvg`/`playKilldot` in zeno_personalmenu/html/combat.js.
fn dot_shape(look: &Look, h: usize) -> Option<Dot> {
    let color = *COLORS.get(look.kill_color.checked_sub(1)?)?;
    let px = |n: f64, min: f64| (n * h as f64 / 1080.0).round().max(min);
    let f = [0.75, 1.0, 1.5][look.kill_size.min(2)];
    let (mut fill, mut ring) = (vec![], vec![]);
    let reach = px(14.0 * f, 6.0) as i32 + 4;
    if look.kill_form == 0 {
        let r = 5.0 * f * h as f64 / 1080.0;
        let stroke = px(1.5, 1.0);
        for y in -reach..=reach {
            for x in -reach..=reach {
                let d = ((x as f64 + 0.5).powi(2) + (y as f64 + 0.5).powi(2)).sqrt();
                if d < r - stroke / 2.0 - 0.5 {
                    fill.push((x, y));
                } else if d > r - 0.2 && d < r + stroke / 2.0 {
                    ring.push((x, y));
                }
            }
        }
    } else {
        let plus = look.kill_form == 3;
        let (t, l) = (px(2.5 * f, 1.0), px(8.0 * f, 1.0));
        let g = if plus { 0.0 } else { px(4.0 * f, 0.0) };
        let a = -(t / 2.0).floor();
        let b = a + t;
        let boxes: Vec<[f64; 4]> = if plus {
            vec![[a - l, a, l * 2.0 + t, t], [a, a - l, t, l * 2.0 + t]]
        } else {
            vec![[a - g - l, a, l, t], [b + g, a, l, t], [a, a - g - l, t, l], [a, b + g, t, l]]
        };
        let c = a + t / 2.0;
        let o = px(1.0, 1.0);
        let inside = |x: f64, y: f64, e: f64| boxes.iter().any(|r| x > r[0] - e && x < r[0] + r[2] + e && y > r[1] - e && y < r[1] + r[3] + e);
        for y in -reach..=reach {
            for x in -reach..=reach {
                let (mut u, mut v) = (x as f64 + 0.5, y as f64 + 0.5);
                if look.kill_form == 2 {
                    let (dx, dy) = (u - c, v - c);
                    let s = std::f64::consts::FRAC_1_SQRT_2;
                    u = c + (dx + dy) * s;
                    v = c + (dy - dx) * s;
                }
                if inside(u, v, if look.kill_form == 2 { -0.4 } else { 0.0 }) {
                    fill.push((x, y));
                } else if !inside(u, v, 0.3) && inside(u, v, o) {
                    ring.push((x, y));
                }
            }
        }
    }
    Some(Dot { color, fill, ring })
}

fn all_dots(look: &Look, h: usize) -> Vec<Dot> {
    let colors = if look.kill_color == 0 { 1..=COLORS.len() } else { look.kill_color..=look.kill_color };
    colors
        .flat_map(|kill_color| (0..4).flat_map(move |kill_form| (0..3).map(move |kill_size| (kill_color, kill_form, kill_size))))
        .filter_map(|(kill_color, kill_form, kill_size)| dot_shape(&Look { kill_color, kill_form, kill_size, ..look.clone() }, h))
        .collect()
}

impl Dot {
    /// Farbe sitzt auf der Form und der dunkle Rand liegt drumherum.
    fn sees(&self, c: &Img, cx: f64, cy: f64) -> bool {
        let get = |p: &(i32, i32)| {
            let (x, y) = (cx.floor() as i32 + p.0, cy.floor() as i32 + p.1);
            (x >= 0 && y >= 0 && (x as usize) < c.w && (y as usize) < c.h).then(|| c.at(x as usize, y as usize))
        };
        let near = |p: [u8; 3]| (0..3).map(|i| (p[i] as i32 - self.color[i] as i32).pow(2)).sum::<i32>() < 80 * 80;
        let hit = self.fill.iter().filter_map(get).filter(|p| near(*p)).count();
        if self.fill.is_empty() || hit * 100 < self.fill.len() * 70 {
            return false;
        }
        let luma = |p: [u8; 3]| p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32;
        let own = luma(self.color);
        let dark = self.ring.iter().filter_map(get).filter(|p| !near(*p) && luma(*p) < (own * 7 / 10).max(700)).count();
        dark * 100 >= self.ring.len() * 60
    }
}

// --- Kill-Meldung (Windows-Texterkennung) ---------------------------------------------------

pub struct Ocr(OcrEngine);

impl Ocr {
    pub fn new() -> Result<Self> {
        let de = Language::CreateLanguage(&HSTRING::from("de-DE")).and_then(|l| OcrEngine::TryCreateFromLanguage(&l));
        de.or_else(|_| OcrEngine::TryCreateFromUserProfileLanguages()).map(Ocr).map_err(|_| anyhow!("Windows-Texterkennung fehlt (Sprachpaket Deutsch)"))
    }

    pub fn lines(&self, img: &Img, full_h: usize) -> Result<Vec<String>> {
        let s = (3.0 * 720.0 / full_h as f64).max(1.0);
        let big = if s > 1.0 { img.resize((img.w as f64 * s) as usize, (img.h as f64 * s) as usize) } else { img.clone() };
        let w = DataWriter::new()?;
        w.WriteBytes(&big.px)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&w.DetachBuffer()?, BitmapPixelFormat::Bgra8, big.w as i32, big.h as i32)?;
        let res = self.0.RecognizeAsync(&bmp)?.join()?;
        Ok(res.Lines()?.into_iter().filter_map(|l| l.Text().ok()).map(|t| t.to_string()).collect())
    }
}

fn tokens(s: &str) -> Vec<String> {
    let t: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'ä' => 'a',
            'ö' => 'o',
            'ü' => 'u',
            'ß' => 's',
            c if c.is_ascii_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    t.split_whitespace().map(String::from).collect()
}

/// Ähnlichkeit 0..1 über die längste gemeinsame Teilfolge.
fn ratio(a: &str, b: &str) -> f64 {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let mut row = vec![0usize; b.len() + 1];
    for x in &a {
        let mut diag = 0;
        for (j, y) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = if x == y { diag + 1 } else { up.max(row[j]) };
            diag = up;
        }
    }
    2.0 * row[b.len()] as f64 / (a.len() + b.len()) as f64
}

fn has(t: &[String], word: &str, min: f64) -> bool {
    t.iter().any(|x| ratio(x, word) >= min)
}

/// „Du hast X (ID n) getötet“ – Tode („Du wurdest von …“) zählen nicht.
/// Fehlt der Anfang durch schlechte Bildqualität, reicht „… 440) getötet“ ohne „von“.
pub fn kill_line(line: &str) -> Option<String> {
    let t = tokens(line);
    let bad = ["wurde", "wurdest", "dich", "killer", "meter", "weste"];
    if bad.iter().any(|b| has(&t, b, 0.8) || (b.len() >= 5 && t.iter().any(|x| x.contains(b)))) {
        return None;
    }
    let end = t.iter().position(|x| ratio(x, "getotet") >= 0.84)?;
    let full = has(&t, "du", 0.7) || has(&t, "hast", 0.7);
    let rest = !t.iter().any(|x| x == "von") && t[..end].iter().any(|x| x.len() <= 5 && x.bytes().filter(u8::is_ascii_digit).count() >= 2);
    (full || rest).then(|| t.join(" "))
}

/// Lange Namen brechen um: „Du hast X (ID n)“ / „getötet“ stehen dann in zwei Zeilen.
pub fn kill_lines(lines: &[String]) -> Vec<String> {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if let Some(k) = kill_line(l) {
            out.push(k);
        } else if let Some(next) = lines.get(i + 1) {
            if has(&tokens(l), "hast", 0.75) && tokens(next).len() <= 2 {
                out.extend(kill_line(&format!("{l} {next}")));
            }
        }
    }
    out
}

fn same_notify(a: &str, b: &str) -> bool {
    let id = |s: &str| {
        let t: Vec<&str> = s.split(' ').collect();
        t.windows(2).find(|w| w[0] == "id" && w[1].bytes().all(|c| c.is_ascii_digit())).map(|w| w[1].to_string())
    };
    match (id(a), id(b)) {
        (Some(x), Some(y)) => x == y,
        _ => ratio(a, b) >= 0.72,
    }
}

// --- Zusammenspiel --------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Kill(f64),
    Death(f64),
}

/// Zählt nur, wenn mehr zu sehen ist als im Zeitfenster davor.
struct Edge {
    rearm: f64,
    hist: VecDeque<(f64, usize)>,
}

impl Edge {
    fn new(rearm: f64) -> Self {
        Edge { rearm, hist: VecDeque::new() }
    }
    fn push(&mut self, t: f64, n: usize) -> bool {
        while self.hist.front().is_some_and(|x| t - x.0 > self.rearm) {
            self.hist.pop_front();
        }
        let max = self.hist.iter().map(|x| x.1).max().unwrap_or(0);
        self.hist.push_back((t, n));
        n > max
    }
}

pub struct Text {
    pub t: f64,
    pub notify: Vec<String>,
    pub death: bool,
}

pub struct Detector {
    w: usize,
    h: usize,
    off: [usize; 4],
    gta: GtaX,
    /// Jede Form und Größe, dazu die eingestellte oder jede Farbe
    dots: Vec<Dot>,
    /// Könnte auch das eigene Crosshair sein: nur zum genauen Datieren, nicht als eigener Kill.
    dot_weak: bool,
    gta_edge: Edge,
    dot_edge: Edge,
    text_edge: Edge,
    death_edge: Edge,
    weak: VecDeque<f64>,
    seen: Vec<(f64, String)>,
    open_mark: VecDeque<f64>,
    open_text: VecDeque<f64>,
}

impl Detector {
    pub fn new(w: u32, h: u32, cfg: &Config) -> Self {
        let l = &cfg.look;
        Detector {
            w: w as usize,
            h: h as usize,
            off: region_px(w, h),
            gta: GtaX::new(),
            dots: all_dots(l, h as usize),
            dot_weak: l.kill_color == 0 || l.cross_color == l.kill_color,
            gta_edge: Edge::new(1.5),
            dot_edge: Edge::new(0.35),
            text_edge: Edge::new(4.0),
            death_edge: Edge::new(30.0),
            weak: VecDeque::new(),
            seen: vec![],
            open_mark: VecDeque::new(),
            open_text: VecDeque::new(),
        }
    }

    fn part(&self, img: &Img, r: [f64; 4]) -> Img {
        let (x, y) = ((r[0] * self.w as f64) as usize, (r[1] * self.h as f64) as usize);
        let (x2, y2) = ((r[2] * self.w as f64) as usize, (r[3] * self.h as f64) as usize);
        img.crop(x.saturating_sub(self.off[0]), y.saturating_sub(self.off[1]), x2 - x, y2 - y)
    }

    pub fn text_parts(&self, img: &Img) -> (Img, Img) {
        (self.part(img, NOTIFY), self.part(img, DEATH))
    }

    pub fn frame(&mut self, t: f64, img: &Img) -> Option<Event> {
        let half = self.h / 12;
        let (cx, cy) = (self.w / 2, self.h / 2);
        let c = img.crop(cx - half - self.off[0], cy - half - self.off[1], half * 2, half * 2);
        let gta = self.gta.score(&c, self.h) >= 0.55;
        let mut dot = self.dots.iter().filter(|d| d.sees(&c, half as f64, half as f64)).count();
        if !self.dot_weak {
            dot = dot.min(1);
        }
        let gta = self.gta_edge.push(t, gta as usize);
        let dot = self.dot_edge.push(t, dot);
        if dot && self.dot_weak {
            self.weak.push_back(t);
            if self.weak.len() > 20 {
                self.weak.pop_front();
            }
        }
        if !gta && !(dot && !self.dot_weak) {
            return None;
        }
        // GTA-X und Killdot zeigen denselben Treffer
        if self.open_mark.back().is_some_and(|x| t - x < 0.3) {
            return None;
        }
        self.open_text.retain(|x| t - x < SAME_KILL_S);
        if self.open_text.pop_front().is_some() {
            return None;
        }
        self.open_mark.push_back(t);
        Some(Event::Kill(t))
    }

    pub fn text(&mut self, r: &Text) -> Vec<Event> {
        let t = r.t;
        let mut out = vec![];
        self.seen.retain(|s| t - s.0 <= 15.0);
        let found = kill_lines(&r.notify);
        let mut fresh = 0;
        for l in &found {
            match self.seen.iter_mut().find(|s| same_notify(l, &s.1)) {
                Some(s) => s.0 = t,
                None => {
                    self.seen.push((t, l.clone()));
                    fresh += 1;
                }
            }
        }
        if self.text_edge.push(t, found.len()) {
            for _ in 0..fresh {
                self.open_mark.retain(|x| t - x < SAME_KILL_S);
                if self.open_mark.pop_front().is_some() {
                    continue;
                }
                self.open_text.push_back(t);
                let exact = self.weak.iter().rev().find(|x| t - **x < 3.0).copied();
                out.push(Event::Kill(exact.unwrap_or((t - 0.4).max(0.0))));
            }
        }
        if self.death_edge.push(t, r.death as usize) {
            out.push(Event::Death(t));
        }
        out
    }
}

pub fn read_text(ocr: &Ocr, t: f64, notify: &Img, death: &Img, full_h: usize) -> Text {
    let is_death = ocr.lines(death, full_h).unwrap_or_default().iter().any(|l| has(&tokens(l), "bewusstlos", 0.84));
    Text { t, notify: ocr.lines(notify, full_h).unwrap_or_default(), death: is_death }
}

/// Fertiges Video durchsuchen: Kill- und Todeszeitpunkte in Sekunden.
pub fn scan(path: &std::path::Path, cfg: &Config) -> Result<(Vec<f64>, Vec<f64>)> {
    use std::io::Read;
    let info = crate::ff::probe(path)?;
    let [x, y, w, h] = region_px(info.width, info.height);
    let mut child = crate::ff::command("ffmpeg", true)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-an", "-vf", &format!("fps={FPS},crop={w}:{h}:{x}:{y}"), "-f", "rawvideo", "-pix_fmt", "bgra", "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let mut det = Detector::new(info.width, info.height, cfg);
    let ocr = Ocr::new().ok();
    let (mut kills, mut deaths) = (vec![], vec![]);
    let mut img = Img { w, h, px: vec![0; w * h * 4] };
    let mut n = 0u64;
    while pipe.read_exact(&mut img.px).is_ok() {
        let t = n as f64 / FPS;
        let mut ev: Vec<Event> = det.frame(t, &img).into_iter().collect();
        if n % 4 == 0 {
            if let Some(o) = &ocr {
                let (a, b) = det.text_parts(&img);
                ev.extend(det.text(&read_text(o, t, &a, &b, info.height as usize)));
            }
        }
        for e in ev {
            match e {
                Event::Kill(t) => kills.push(t),
                Event::Death(t) => deaths.push(t),
            }
        }
        n += 1;
    }
    let _ = child.wait();
    kills.sort_by(f64::total_cmp);
    Ok((kills, deaths))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(form: usize, color: usize, size: usize) -> Config {
        let mut c = Config::default();
        c.look = Look { kill_form: form, kill_color: color, kill_size: size, cross_form: 0, cross_color: 0 };
        c
    }

    fn scene(w: usize, h: usize, seed: u32) -> Img {
        let [_, _, rw, rh] = region_px(w as u32, h as u32);
        let mut s = seed.wrapping_mul(2654435761).max(1);
        let mut px = vec![255; rw * rh * 4];
        for y in 0..rh {
            for x in 0..rw {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                let base = 60 + ((x / 23 + y / 17 + seed as usize) % 5) as u32 * 30;
                let i = (y * rw + x) * 4;
                for k in 0..3 {
                    px[i + k] = (base + (s >> (k * 8)) % 24) as u8;
                }
            }
        }
        Img { w: rw, h: rh, px }
    }

    fn paint(img: &mut Img, look: &Look, w: usize, h: usize) {
        let d = dot_shape(look, h).unwrap();
        let [ox, oy, ..] = region_px(w as u32, h as u32);
        let (cx, cy) = ((w / 2 - ox) as i32, (h / 2 - oy) as i32);
        for (list, c) in [(&d.ring, [12, 12, 12]), (&d.fill, d.color)] {
            for p in list {
                let i = ((cy + p.1) as usize * img.w + (cx + p.0) as usize) * 4;
                img.px[i] = c[2];
                img.px[i + 1] = c[1];
                img.px[i + 2] = c[0];
            }
        }
    }

    #[test]
    fn jeder_killdot_720() {
        killdots(1280, 720);
    }

    #[test]
    fn jeder_killdot_1080() {
        killdots(1920, 1080);
    }

    #[test]
    fn jeder_killdot_1440() {
        killdots(2560, 1440);
    }

    fn killdots(w: usize, h: usize) {
        {
            for form in 0..4 {
                for color in 1..=9 {
                    for size in 0..3 {
                        let c = cfg(form, color, size);
                        let mut det = Detector::new(w as u32, h as u32, &c);
                        let mut n = 0;
                        for i in 0..12 {
                            let mut img = scene(w, h, i);
                            if (5..9).contains(&i) {
                                paint(&mut img, &c.look, w, h);
                            }
                            n += det.frame(i as f64 / FPS, &img).is_some() as usize;
                        }
                        assert_eq!(n, 1, "{w}x{h} Form {form} Farbe {color} Größe {size}");
                    }
                }
            }
        }
    }

    /// Ohne Einstellung zählt die Meldung, der Killdot (egal welcher) liefert den Zeitpunkt.
    #[test]
    fn killdot_egal() {
        for (form, color, size) in [(0, 1, 0), (1, 4, 1), (2, 9, 2), (3, 7, 1), (0, 3, 2)] {
            let shown = cfg(form, color, size);
            let mut det = Detector::new(1920, 1080, &Config::default());
            for i in 0..8 {
                let mut img = scene(1920, 1080, i);
                if (4..7).contains(&i) {
                    paint(&mut img, &shown.look, 1920, 1080);
                }
                assert!(det.frame(i as f64 / FPS, &img).is_none(), "ein Killdot allein ist kein Kill");
            }
            let line = vec!["Du hast Max (ID 42) getötet".to_string()];
            assert_eq!(det.text(&Text { t: 2.0, notify: line, death: false }), vec![Event::Kill(4.0 / FPS)], "Form {form} Farbe {color} Größe {size}");
        }
    }

    #[test]
    fn meldungen() {
        assert!(kill_line("Du hast Max Mustermann (ID 42) getötet").is_some());
        assert!(kill_line("Du hast Max Mustermann (ID 42) getotet").is_some());
        assert!(kill_line("Du wurdest von Max (ID 42) getötet - Killer: 120 HP, 50 Weste").is_none());
        assert!(kill_line("Du hast Max (ID 42) K.O. geschlagen").is_none());
        assert!(kill_line("Sato(n 4'40)getOtet").is_some());
        assert!(kill_line("sato (n 440) getötet").is_some());
        assert!(kill_line("getötet - Kner: 120 HP, 50 Weste").is_none());
        assert!(kill_line("tkJ wurd%t von Kevin 00 440) getötet").is_none());
        let two = |a: &str, b: &str| kill_lines(&[a.to_string(), b.to_string()]).len();
        assert_eq!(two("Du hast Maximilian Mustermann-Schneider (ID 1440)", "getötet"), 1);
        assert_eq!(two("Du wurdest von Kevin Sato (ID 440)", "getötet - Killer: 0 HP, 0 Weste"), 0);
        assert!(same_notify("du hast max id 42 getotet", "du hast mox id 42 getotet"));
        assert!(!same_notify("du hast max id 42 getotet", "du hast max id 43 getotet"));
    }

    #[test]
    fn meldung_und_killdot_sind_ein_kill() {
        let c = cfg(2, 2, 1);
        let mut det = Detector::new(1920, 1080, &c);
        let mut img = scene(1920, 1080, 1);
        assert!(det.frame(0.0, &img).is_none());
        paint(&mut img, &c.look, 1920, 1080);
        assert!(det.frame(1.0, &img).is_some());
        let line = |id| vec![format!("Du hast Max (ID {id}) getötet")];
        assert!(det.text(&Text { t: 2.0, notify: line(1), death: false }).is_empty());
        assert_eq!(det.text(&Text { t: 9.0, notify: line(2), death: false }).len(), 1);
    }
}

//! Clips, Bilder und Montagen im Ausgabeordner samt Kill-Marken und geteilten Links.
use crate::config::{self, Config};
use crate::ff;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub kills: Vec<f64>,
    pub deaths: Vec<f64>,
    /// false = noch nicht nach Kills durchsucht
    pub scanned: bool,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub audio: bool,
    pub share: Option<Share>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Share {
    pub id: String,
    pub url: String,
}

#[derive(Serialize)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub time: u64,
    pub meta: Meta,
}

pub struct Library {
    file: PathBuf,
    map: Mutex<BTreeMap<String, Meta>>,
}

fn kind(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name.contains(".part.") {
        return None;
    }
    match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "mp4" if name.starts_with("montage") => Some("montage"),
        "mp4" if name.starts_with("aufnahme") => Some("aufnahme"),
        "mp4" => Some("clip"),
        "png" | "jpg" | "jpeg" => Some("bild"),
        _ => None,
    }
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(['.', '_']));
        if hidden {
            continue;
        }
        if p.is_dir() {
            // Intro und Musik enthalten Bausteine, keine Clips
            if depth > 0 && !p.file_name().is_some_and(|n| n == "Intro" || n == "Musik") {
                walk(&p, depth - 1, out);
            }
        } else if kind(&p).is_some() {
            out.push(p);
        }
    }
}

impl Library {
    pub fn load() -> Self {
        let file = config::dir().join("bibliothek.json");
        let map = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Library { file, map: Mutex::new(map) }
    }

    pub fn update(&self, path: &Path, f: impl FnOnce(&mut Meta)) -> Result<()> {
        let mut m = self.map.lock().unwrap();
        f(m.entry(path.to_string_lossy().into()).or_default());
        config::write_atomic(&self.file, &serde_json::to_vec(&*m)?)
    }

    pub fn meta(&self, path: &Path) -> Meta {
        self.map.lock().unwrap().get(&*path.to_string_lossy()).cloned().unwrap_or_default()
    }

    /// Meta mit Länge und Auflösung, bei Bedarf frisch aus der Datei gelesen.
    pub fn details(&self, path: &Path) -> Result<Meta> {
        let m = self.meta(path);
        if m.duration > 0.0 {
            return Ok(m);
        }
        let i = ff::probe(path)?;
        self.update(path, |m| (m.duration, m.width, m.height, m.audio) = (i.duration, i.width, i.height, i.audio))?;
        Ok(self.meta(path))
    }

    pub fn list(&self, cfg: &Config) -> Vec<Item> {
        let mut files = vec![];
        walk(&cfg.output, 2, &mut files);
        let map = self.map.lock().unwrap();
        let mut out: Vec<Item> = files
            .into_iter()
            .filter_map(|p| {
                let md = p.metadata().ok()?;
                let path = p.to_string_lossy().to_string();
                Some(Item {
                    name: p.file_name()?.to_string_lossy().into(),
                    kind: kind(&p)?,
                    size: md.len(),
                    time: md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs(),
                    meta: map.get(&path).cloned().unwrap_or_default(),
                    path,
                })
            })
            .collect();
        out.sort_by(|a, b| b.time.cmp(&a.time));
        out
    }

    /// Nur Dateien aus dem Ausgabeordner anfassen.
    pub fn check(&self, cfg: &Config, path: &str) -> Result<PathBuf> {
        let p = PathBuf::from(path);
        let (full, root) = (p.canonicalize().map_err(|_| anyhow!("Datei nicht gefunden"))?, cfg.output.canonicalize()?);
        if !full.starts_with(root) || kind(&p).is_none() {
            bail!("Datei gehört nicht zu den Clips");
        }
        Ok(p)
    }

    pub fn scan(&self, path: &Path, cfg: &Config) -> Result<Meta> {
        self.details(path)?;
        let (kills, deaths) = crate::detect::scan(path, cfg)?;
        self.update(path, |m| (m.kills, m.deaths, m.scanned) = (kills, deaths, true))?;
        Ok(self.meta(path))
    }

    pub fn thumb(&self, path: &Path) -> Result<PathBuf> {
        let md = path.metadata()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (path, md.len(), md.modified()?).hash(&mut h);
        let dir = config::cache().join("vorschau");
        let dst = dir.join(format!("{:016x}.jpg", h.finish()));
        if dst.is_file() {
            return Ok(dst);
        }
        std::fs::create_dir_all(&dir)?;
        let mut a: Vec<String> = vec![];
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) {
            let m = self.details(path)?;
            let at = m.kills.first().copied().unwrap_or(m.duration * 0.5).min((m.duration - 0.3).max(0.0));
            a.extend(["-ss".into(), format!("{at:.2}")]);
        }
        let tmp = dst.with_extension("part.jpg");
        a.extend(["-i".into(), path.to_string_lossy().into(), "-frames:v".into(), "1".into(), "-vf".into(), "scale=480:-2".into(), "-q:v".into(), "4".into(), "-update".into(), "1".into()]);
        a.push(tmp.to_string_lossy().into());
        ff::run(&a)?;
        std::fs::rename(&tmp, &dst)?;
        Ok(dst)
    }

    pub fn trim(&self, path: &Path, from: f64, to: f64) -> Result<PathBuf> {
        let m = self.details(path)?;
        let (from, to) = (from.max(0.0), to.min(m.duration));
        if to - from < 0.5 {
            bail!("Der Ausschnitt ist zu kurz");
        }
        let stem = path.file_stem().unwrap().to_string_lossy();
        let dst = crate::recorder::free_name(path.parent().unwrap(), &format!("{stem}_schnitt"), "mp4");
        let tmp = dst.with_extension("part.mp4");
        let before = ["-ss".into(), format!("{from:.3}"), "-i".into(), path.to_string_lossy().into(), "-t".into(), format!("{:.3}", to - from)];
        let mut after: Vec<String> = ["-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"].map(String::from).to_vec();
        after.push(tmp.to_string_lossy().into());
        ff::encode(&before, 18, &after)?;
        std::fs::rename(&tmp, &dst)?;
        let cut = |v: &[f64]| v.iter().filter(|k| **k >= from && **k <= to).map(|k| k - from).collect::<Vec<_>>();
        self.update(&dst, |n| (n.kills, n.deaths, n.scanned) = (cut(&m.kills), cut(&m.deaths), m.scanned))?;
        self.details(&dst)?;
        Ok(dst)
    }

    pub fn delete(&self, path: &Path) -> Result<()> {
        trash::delete(path)?;
        let mut m = self.map.lock().unwrap();
        m.remove(&*path.to_string_lossy());
        config::write_atomic(&self.file, &serde_json::to_vec(&*m)?)
    }
}

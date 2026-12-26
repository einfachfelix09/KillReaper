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

/// Mehrere Dateien mit demselben Inhalt; die erste ist die, die bleiben sollte.
#[derive(Debug, Serialize)]
pub struct Twins {
    /// true = Byte für Byte gleich, false = derselbe Moment noch einmal
    pub exact: bool,
    pub paths: Vec<String>,
}

fn is_death(i: &Item) -> bool {
    i.name.to_lowercase().starts_with("death")
}

fn content_hash(p: &Path) -> Result<u64> {
    use std::io::Read;
    let mut f = std::fs::File::open(p)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(h.finish()),
            n => std::hash::Hasher::write(&mut h, &buf[..n]),
        }
    }
}

#[derive(Serialize)]
pub struct Item {
    pub path: String,
    pub name: String,
    pub kind: &'static str,
    pub size: u64,
    pub time: u64,
    pub folder: String,
    /// Kills laut Dateiname, solange der Clip nicht durchsucht ist
    pub hits: u32,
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
        "mp4" if name.starts_with("montage") || path.parent().and_then(Path::file_name).is_some_and(|d| d == "Montagen") => Some("montage"),
        "mp4" if name.starts_with("aufnahme") || is_nvidia_recording(&name) => Some("aufnahme"),
        "mp4" => Some("clip"),
        "png" | "jpg" | "jpeg" => Some("bild"),
        _ => None,
    }
}

/// NVIDIA: „Desktop 2026.11.11 - 20.04.50.01.mp4“ ist eine Aufnahme, mit „.DVR“ eine Sofortwiederholung.
fn is_nvidia_recording(name: &str) -> bool {
    !name.contains(".dvr.") && name.contains(" - ") && name_time(name).is_some()
}

/// Aufnahmezeit aus dem Dateinamen; die Dateizeit stimmt nach Kopieren oder späterem Schneiden nicht.
fn name_time(name: &str) -> Option<u64> {
    let digits: Vec<&str> = name.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).collect();
    digits.windows(6).find_map(|w| {
        if w[0].len() != 4 || w[1..].iter().any(|s| s.len() != 2) {
            return None;
        }
        let t = chrono::NaiveDateTime::parse_from_str(&w.join("-"), "%Y-%m-%d-%H-%M-%S").ok()?;
        u64::try_from(t.and_local_timezone(chrono::Local).earliest()?.timestamp()).ok()
    })
}

/// „kill3_2026-…“ = 3 Kills, „kill_2026-…“ = 1.
fn name_kills(name: &str) -> u32 {
    match name.strip_prefix("kill").and_then(|r| r.split_once('_')) {
        Some(("", _)) => 1,
        Some((n, _)) => n.parse().unwrap_or(0),
        None => 0,
    }
}

const UNSORTED: &str = "Nicht einsortiert";

fn folder_name(root: &Path, file: &Path) -> String {
    let rel = file.parent().and_then(|p| p.strip_prefix(root).ok()).filter(|r| !r.as_os_str().is_empty());
    match rel {
        Some(r) => r.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join(" › "),
        None => root.file_name().unwrap_or(root.as_os_str()).to_string_lossy().into(),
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
        let mut files: Vec<(PathBuf, String)> = vec![];
        let mut known = std::collections::HashSet::new();
        for root in cfg.roots() {
            let mut found = vec![];
            walk(root, 3, &mut found);
            for p in found {
                if known.insert(p.clone()) {
                    let folder = if root == &cfg.output && p.parent() == Some(root) { UNSORTED.into() } else { folder_name(root, &p) };
                    files.push((p, folder));
                }
            }
        }
        let map = self.map.lock().unwrap();
        let mut out: Vec<Item> = files
            .into_iter()
            .filter_map(|(p, folder)| {
                let md = p.metadata().ok()?;
                let path = p.to_string_lossy().to_string();
                let name = p.file_name()?.to_string_lossy().to_string();
                Some(Item {
                    folder,
                    hits: name_kills(&name),
                    kind: kind(&p)?,
                    size: md.len(),
                    time: name_time(&name).or_else(|| Some(md.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs()))?,
                    name,
                    meta: map.get(&path).cloned().unwrap_or_default(),
                    path,
                })
            })
            .collect();
        out.sort_by(|a, b| b.time.cmp(&a.time));
        out
    }

    /// Nur Dateien aus den Ordnern der Bibliothek anfassen.
    pub fn check(&self, cfg: &Config, path: &str) -> Result<PathBuf> {
        let p = PathBuf::from(path);
        let full = p.canonicalize().map_err(|_| anyhow!("Datei nicht gefunden"))?;
        if !cfg.roots().filter_map(|r| r.canonicalize().ok()).any(|r| full.starts_with(r)) || kind(&p).is_none() {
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

    /// Gruppen doppelter Dateien, die beste zuerst. `step` liefert false zum Abbrechen.
    pub fn twins(&self, cfg: &Config, step: &dyn Fn(f64) -> bool) -> Result<Vec<Twins>> {
        let mut items = self.list(cfg);
        // Behalten wird, was geteilt ist, dann was einsortiert ist, dann das ältere
        let own = [UNSORTED];
        items.sort_by_key(|i| (i.meta.share.is_none(), own.contains(&i.folder.as_str()), !i.meta.scanned, i.time, i.path.len()));
        let mut sizes: BTreeMap<u64, Vec<&Item>> = BTreeMap::new();
        for i in &items {
            sizes.entry(i.size).or_default().push(i);
        }
        let same: Vec<_> = sizes.into_values().filter(|v| v.len() > 1).collect();
        let mut near: Vec<&Item> = vec![];
        let mut extra = std::collections::HashSet::new();
        let mut out = vec![];
        for (n, group) in same.iter().enumerate() {
            if !step(n as f64 / same.len() as f64 * 0.6) {
                bail!("Abgebrochen");
            }
            let mut by: BTreeMap<u64, Vec<&Item>> = BTreeMap::new();
            for i in group {
                by.entry(content_hash(Path::new(&i.path))?).or_default().push(i);
            }
            for v in by.into_values().filter(|v| v.len() > 1) {
                extra.extend(v[1..].iter().map(|i| i.path.clone()));
                out.push(Twins { exact: true, paths: v.iter().map(|i| i.path.clone()).collect() });
            }
        }
        near.extend(items.iter().filter(|i| i.kind == "clip" && !extra.contains(&i.path) && !i.name.contains("_schnitt") && name_time(&i.name).is_some()));
        near.sort_by_key(|i| i.time);
        // Derselbe Augenblick, zweimal geschnitten: gleiche Uhrzeit und fast gleiche Länge
        let mut used = vec![false; near.len()];
        for a in 0..near.len() {
            if used[a] {
                continue;
            }
            if !step(0.6 + a as f64 / near.len() as f64 * 0.4) {
                bail!("Abgebrochen");
            }
            let close: Vec<usize> = (a + 1..near.len()).take_while(|b| near[*b].time - near[a].time <= 1).filter(|b| !used[*b] && is_death(near[*b]) == is_death(near[a])).collect();
            if close.is_empty() {
                continue;
            }
            let Ok(len) = self.details(Path::new(&near[a].path)).map(|m| m.duration) else { continue };
            let mut group = vec![near[a]];
            for b in close {
                if self.details(Path::new(&near[b].path)).is_ok_and(|m| (m.duration - len).abs() <= 1.5) {
                    used[b] = true;
                    group.push(near[b]);
                }
            }
            if group.len() > 1 {
                group.sort_by_key(|i| (i.meta.share.is_none(), own.contains(&i.folder.as_str()), std::cmp::Reverse(i.size)));
                out.push(Twins { exact: false, paths: group.iter().map(|i| i.path.clone()).collect() });
            }
        }
        Ok(out)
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

    pub fn delete(&self, paths: &[PathBuf]) -> Result<()> {
        let done = trash::delete_all(paths);
        let mut m = self.map.lock().unwrap();
        for p in paths.iter().filter(|p| !p.exists()) {
            m.remove(&*p.to_string_lossy());
        }
        config::write_atomic(&self.file, &serde_json::to_vec(&*m)?)?;
        Ok(done?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!((name_kills("kill3_2026-10-31_23-58-05_LSPD.mp4"), name_kills("kill_2026-11-12_23-42-33.mp4"), name_kills("killer.mp4")), (3, 1, 0));
        let t = |s| chrono::DateTime::from_timestamp(name_time(s).unwrap() as i64, 0).unwrap().with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M:%S").to_string();
        assert_eq!(t("kill2_2026-12-08_22-29-13_ICA.mp4"), "08.12.2026 22:29:13");
        assert_eq!(t("Desktop 2026.11.11 - 20.04.50.01.mp4"), "11.11.2026 20:04:50");
        assert_eq!(name_time("pol.png"), None);
        assert_eq!(kind(Path::new("Desktop 2026.11.11 - 20.04.50.01.mp4")), Some("aufnahme"));
        assert_eq!(kind(Path::new("EA SPORTS FC 27 2026.09.18 - 23.36.40.26.DVR.mp4")), Some("clip"));
        assert_eq!(folder_name(Path::new("E:/K"), Path::new("E:/K/Tode/LSPD/a.mp4")), "Tode › LSPD");
        assert_eq!(folder_name(Path::new("E:/K"), Path::new("E:/K/a.mp4")), "K");
    }

    #[test]
    fn finds_twins() {
        let base = std::env::temp_dir().join(format!("killreaper-doppelt-{}", std::process::id()));
        std::fs::create_dir_all(base.join("ICA")).unwrap();
        for (f, c) in [("kill_2026-12-08_22-29-13.mp4", "gleich"), ("ICA/kill_2026-12-08_22-29-13_ICA.mp4", "gleich"), ("kill_2026-12-09_10-00-00.mp4", "anders")] {
            std::fs::write(base.join(f), c).unwrap();
        }
        let cfg = Config { output: base.clone(), ..Config::default() };
        let lib = Library { file: base.join("b.json"), map: Mutex::default() };
        let t = lib.twins(&cfg, &|_| true);
        std::fs::remove_dir_all(&base).unwrap();
        let t = t.unwrap();
        assert_eq!((t.len(), t[0].exact, t[0].paths.len()), (1, true, 2));
        assert!(t[0].paths[0].contains("ICA"), "die einsortierte Datei bleibt");
    }

    #[test]
    fn only_known_folders() {
        let base = std::env::temp_dir().join(format!("killreaper-ordner-{}", std::process::id()));
        for d in ["eigene", "alte", "fremd"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
            std::fs::write(base.join(d).join("kill2_2026-12-08_22-29-13.mp4"), b"x").unwrap();
        }
        let cfg = Config { output: base.join("eigene"), folders: vec![base.join("alte"), base.join("gibt-es-nicht")], ..Config::default() };
        let lib = Library { file: base.join("b.json"), map: Mutex::default() };
        let ok = |d: &str| lib.check(&cfg, &base.join(d).join("kill2_2026-12-08_22-29-13.mp4").to_string_lossy()).is_ok();
        let r = (lib.list(&cfg).len(), ok("eigene"), ok("alte"), ok("fremd"));
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(r, (2, true, true, false));
    }
}

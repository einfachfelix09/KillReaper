//! Einstellungen in %APPDATA%\KillReaper.
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Dieselben Nummern wie im Crosshair-Menü von ZenoCity (zeno_personalmenu).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Look {
    /// Form und Größe des Killdots sind egal, gesucht werden immer alle
    pub kill_form: usize,
    /// 0 = jede Farbe
    pub kill_color: usize,
    pub kill_size: usize,
    pub cross_form: usize,
    pub cross_color: usize,
}

impl Default for Look {
    fn default() -> Self {
        Look { kill_form: 0, kill_color: 0, kill_size: 1, cross_form: 0, cross_color: 0 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub output: PathBuf,
    /// Weitere Ordner, deren Clips mit angezeigt werden
    pub folders: Vec<PathBuf>,
    pub monitor: u32,
    /// 0 = wie der Bildschirm, sonst 720, 1080 oder 1440
    pub height: u32,
    pub fps: u32,
    /// 1 = klein, 2 = normal, 3 = hoch
    pub quality: u32,
    pub replay_s: u32,
    pub replay_on: bool,
    pub only_fivem: bool,
    pub auto_clip: bool,
    pub clip_deaths: bool,
    pub pre_s: f64,
    pub post_s: f64,
    pub cursor: bool,
    pub game_vol: f32,
    pub mic_on: bool,
    pub mic_vol: f32,
    pub look: Look,
    pub key_clip: String,
    pub key_record: String,
    pub key_shot: String,
    pub key_overlay: String,
    /// Roter Punkt mit Laufzeit, solange aufgenommen wird
    pub badge: bool,
    /// Plätze im 3×3-Raster: 0 = oben links, 4 = Mitte, 8 = unten rechts
    pub badge_pos: u32,
    pub toast: bool,
    pub toast_pos: u32,
    pub overlay_pos: u32,
    /// Prozent
    pub overlay_size: u32,
    pub overlay_dim: bool,
    pub server: String,
    pub share_small: bool,
    /// Was Discord an Dateien annimmt: 10 ohne Nitro, 50 oder 500 mit
    pub discord_mb: u32,
    pub music_dir: PathBuf,
}

fn home(var: &str) -> PathBuf {
    PathBuf::from(std::env::var(var).unwrap_or_else(|_| ".".into()))
}

impl Default for Config {
    fn default() -> Self {
        let output = home("USERPROFILE").join("Videos").join("KillReaper");
        Config {
            music_dir: output.join("Musik"),
            output,
            folders: vec![],
            monitor: 0,
            height: 0,
            fps: 60,
            quality: 2,
            replay_s: 60,
            replay_on: true,
            only_fivem: false,
            auto_clip: true,
            clip_deaths: false,
            pre_s: 10.0,
            post_s: 5.0,
            cursor: false,
            game_vol: 1.0,
            mic_on: false,
            mic_vol: 1.0,
            look: Look::default(),
            key_clip: "Alt+F7".into(),
            key_record: "Alt+F8".into(),
            key_shot: "Alt+F6".into(),
            key_overlay: "Alt+F5".into(),
            badge: true,
            badge_pos: 0,
            toast: true,
            toast_pos: 2,
            overlay_pos: 1,
            overlay_size: 100,
            overlay_dim: true,
            server: "https://clip.zenocity.cc".into(),
            share_small: true,
            discord_mb: 10,
        }
    }
}

pub fn dir() -> PathBuf {
    std::env::var("KILLREAPER_DATEN").map(PathBuf::from).unwrap_or_else(|_| home("APPDATA").join("KillReaper"))
}

/// Die App hieß früher „Zeno Clips“, dann kurz „Abzug“ und „Fragkiste“: Einstellungen, Kill-Marken und Vorschaubilder übernehmen.
fn adopt_old() {
    if std::env::var_os("KILLREAPER_DATEN").is_some() {
        return;
    }
    for new in [dir(), cache()] {
        for name in ["Fragkiste", "Abzug", "ZenoClips"] {
            let old = new.with_file_name(name);
            if !new.exists() && old.is_dir() {
                let _ = std::fs::rename(old, &new);
            }
        }
    }
}

pub fn cache() -> PathBuf {
    std::env::var("KILLREAPER_DATEN").map(|d| PathBuf::from(d).join("cache")).unwrap_or_else(|_| home("LOCALAPPDATA").join("KillReaper"))
}

pub fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = path.with_extension("neu");
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

impl Config {
    pub fn load() -> Self {
        adopt_old();
        let mut c: Config = std::fs::read(dir().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        c.clamp();
        c
    }

    pub fn clamp(&mut self) {
        for p in [&mut self.badge_pos, &mut self.toast_pos, &mut self.overlay_pos] {
            *p = (*p).min(8);
        }
        self.discord_mb = self.discord_mb.clamp(8, 500);
        self.overlay_size = self.overlay_size.clamp(70, 140);
        if ![0, 720, 1080, 1440].contains(&self.height) {
            self.height = 0;
        }
        self.fps = if self.fps == 30 { 30 } else { 60 };
        self.quality = self.quality.clamp(1, 3);
        self.replay_s = self.replay_s.clamp(15, 600);
        self.pre_s = self.pre_s.clamp(2.0, 60.0);
        self.post_s = self.post_s.clamp(1.0, 30.0);
        self.game_vol = self.game_vol.clamp(0.0, 2.0);
        self.mic_vol = self.mic_vol.clamp(0.0, 3.0);
    }

    /// Alle Ordner der Bibliothek, der eigene zuerst.
    pub fn roots(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.output).chain(&self.folders)
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(&dir().join("config.json"), &serde_json::to_vec_pretty(self)?)
    }

    /// Änderungen, für die die laufende Aufnahme neu gestartet werden muss.
    pub fn same_capture(&self, o: &Config) -> bool {
        (self.monitor, self.height, self.fps, self.quality, self.cursor, self.mic_on, &self.look, self.replay_on, self.only_fivem)
            == (o.monitor, o.height, o.fps, o.quality, o.cursor, o.mic_on, &o.look, o.replay_on, o.only_fivem)
            && (self.game_vol, self.mic_vol) == (o.game_vol, o.mic_vol)
    }
}

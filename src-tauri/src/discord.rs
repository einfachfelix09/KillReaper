//! Clips für Discord passend verkleinern.
use crate::library::Meta;
use crate::{config, ff};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

/// Fassung, die unter Discords Dateigrenze bleibt; passt das Original schon, wird es selbst genommen.
pub fn fit(path: &Path, meta: &Meta, mb: u32) -> Result<PathBuf> {
    let limit = mb as u64 * 1_000_000;
    if path.metadata()?.len() <= limit {
        return Ok(path.to_path_buf());
    }
    let dir = config::cache().join("discord");
    // Nur die letzte Fassung aufheben, sie steckt noch in der Zwischenablage
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let dst = dir.join(path.file_name().context("Dateiname fehlt")?);
    let secs = meta.duration.max(0.5);
    let audio = if secs > 180.0 { 64.0 } else { 128.0 };
    let mut total = limit as f64 * 8.0 / secs / 1000.0 * 0.93;
    for _ in 0..3 {
        let video = (total - audio).min(25_000.0);
        if video < 150.0 {
            bail!("Der Clip ist zu lang für {mb} MB. Schneide ihn kürzer.");
        }
        let (edge, fps) = match video as u32 {
            4500.. => (1080, 60),
            1800.. => (720, 60),
            900.. => (720, 30),
            _ => (480, 30),
        };
        let size = if meta.height > meta.width { format!("scale='min({edge},iw)':-2") } else { format!("scale=-2:'min({edge},ih)'") };
        let args: Vec<String> = ["-i", &path.to_string_lossy(), "-vf", &format!("{size},fps={fps}"), "-c:v", "libx264", "-preset", "veryfast", "-b:v", &format!("{video:.0}k"), "-maxrate", &format!("{:.0}k", video * 1.4), "-bufsize", &format!("{:.0}k", video * 2.0), "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", &format!("{audio:.0}k"), "-movflags", "+faststart", &dst.to_string_lossy()]
            .map(String::from)
            .to_vec();
        ff::run(&args)?;
        let got = dst.metadata()?.len();
        if got <= limit {
            return Ok(dst);
        }
        total *= limit as f64 / got as f64 * 0.95;
    }
    bail!("Der Clip ließ sich nicht klein genug machen")
}

//! Montage im Stil der aktuellen Zeno-Videos: Kill nach halbem Takt mit Zoom und Blitz,
//! danach Slow-Motion, Schnitt auf jeden Takt, erster Takt nach dem Anlauf = Drop.
use crate::beats::{self, Analysis};
use crate::{config, ff};
use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;

const SLOW: f64 = 0.55;

#[derive(Deserialize, Clone)]
pub struct Job {
    pub clips: Vec<PathBuf>,
    pub music: Option<PathBuf>,
    /// true = 9:16 für TikTok/Shorts, sonst 16:9
    pub tall: bool,
    /// 720, 1080 oder 1440 (nur 16:9)
    pub height: u32,
    pub title: String,
    pub music_vol: f64,
    pub game_vol: f64,
}

#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub kills: Vec<f64>,
    pub audio: bool,
}

#[derive(Clone, Debug)]
struct Shot {
    src: usize,
    from: f64,
    /// Kill nach so vielen Sekunden im Schnitt
    hit: f64,
    frames: u32,
}

struct Cut {
    shots: Vec<Shot>,
    music_from: f64,
    drop_at: f64,
    total: f64,
}

fn plan(src: &[Source], a: &Analysis) -> Cut {
    let bar = a.bar();
    let step = if bar < 1.4 { bar * 2.0 } else { bar };
    let drop = a.drop.or_else(|| a.downbeats.iter().copied().find(|b| *b >= 6.0)).unwrap_or(4.0);
    let lead = (2.0 * bar).min(drop).max(0.8_f64.min(drop.max(0.8)));
    let music_from = (drop - lead).max(0.0);
    // Jeder Kill bekommt einen Takt; Kills dicht hintereinander bleiben in einem Schnitt zusammen.
    let mut hits: Vec<(usize, f64)> = vec![];
    for (i, s) in src.iter().enumerate() {
        let mut last = f64::MIN;
        for k in &s.kills {
            if k - last >= step * 0.6 {
                hits.push((i, *k));
                last = *k;
            }
        }
    }
    let mut shots = vec![];
    let (mut pos, mut done) = (0.0, 0u32);
    let count = hits.len();
    for (n, (i, kill)) in hits.into_iter().enumerate() {
        let len = if n == 0 { lead } else if n + 1 == count { step * 1.5 } else { step };
        pos += len;
        let end = (pos * 60.0).round() as u32;
        let frames = end - done;
        done = end;
        let d = frames as f64 / 60.0;
        let hit = (d * if n == 0 { 0.8 } else { 0.5 }).min(kill);
        shots.push(Shot { src: i, from: kill - hit, hit, frames });
    }
    Cut { shots, music_from, drop_at: lead, total: done as f64 / 60.0 }
}

fn render_shot(s: &Shot, src: &Source, w: u32, h: u32, crop: &str, out: &Path) -> Result<()> {
    let d = s.frames as f64 / 60.0;
    let (z, after) = (s.hit, d - s.hit);
    let slow = after * SLOW;
    let zoom = format!("(1+0.22*max(0\\,1-abs(t-{z:.3})/0.32)+0.05*t/{d:.3})");
    let mut fc = format!(
        "[0:v]fps=60,{crop},scale={w}:{h}:flags=lanczos,eq=saturation=1.3:contrast=1.1:gamma=1.12,unsharp=5:5:0.6,split[a][b];\
         [a]trim=0:{z:.4},setpts=PTS-STARTPTS[x];\
         [b]trim={z:.4}:{:.4},setpts=(PTS-STARTPTS)/{SLOW},fps=60[y];[x][y]concat=n=2:v=1,\
         scale=w='2*trunc({w}*{zoom}/2)':h='2*trunc({h}*{zoom}/2)':eval=frame,crop={w}:{h},\
         eq=brightness='0.55*max(0\\,1-t/0.13)+0.25*between(t\\,{z:.3}\\,{:.3})':eval=frame,setsar=1,tpad=stop_mode=clone:stop=-1,format=yuv420p[v];",
        z + slow,
        z + 0.06
    );
    let mut a: Vec<String> = vec!["-ss".into(), format!("{:.3}", s.from), "-t".into(), format!("{:.3}", d + 0.3), "-i".into(), src.path.to_string_lossy().into()];
    if src.audio {
        let len = z + slow;
        fc += &format!("[0:a]aresample=48000,aformat=channel_layouts=stereo,atrim=0:{len:.3},afade=t=in:d=0.02,afade=t=out:st={:.3}:d=0.12,apad,atrim=0:{d:.5}[s]", len - 0.12);
    } else {
        fc += &format!("anullsrc=r=48000:cl=stereo,atrim=0:{d:.5}[s]");
    }
    a.extend(["-filter_complex".into(), fc, "-map".into(), "[v]".into(), "-map".into(), "[s]".into()]);
    let after = ["-frames:v", &s.frames.to_string(), "-g", "30", "-c:a", "pcm_s16le"].map(String::from);
    let mut after = after.to_vec();
    after.push(out.to_string_lossy().into());
    ff::encode(&a, 15, &after)
}

fn filter_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").replace(':', "\\:").replace('\'', "")
}

pub struct Done {
    pub path: PathBuf,
    pub kills: Vec<f64>,
}

pub fn render(job: &Job, src: &[Source], out_dir: &Path, progress: &dyn Fn(f64, &str), cancelled: &dyn Fn() -> bool) -> Result<Done> {
    if src.iter().all(|s| s.kills.is_empty()) {
        bail!("In den gewählten Clips ist kein Kill markiert");
    }
    progress(0.02, "Musik wird analysiert");
    let ana = match &job.music {
        Some(m) => beats::analyze(m)?,
        None => Analysis::silent(),
    };
    let cut = plan(src, &ana);
    let (w, h, crop) = match (job.tall, job.height) {
        (true, _) => (1080, 1080, "crop='min(iw,ih)':'min(iw,ih)'"),
        (_, 720) => (1280, 720, "crop='min(iw,ih*16/9)':'min(ih,iw*9/16)'"),
        (_, 1440) => (2560, 1440, "crop='min(iw,ih*16/9)':'min(ih,iw*9/16)'"),
        _ => (1920, 1080, "crop='min(iw,ih*16/9)':'min(ih,iw*9/16)'"),
    };
    let tmp = config::cache().join(format!("montage-{}", std::process::id())).join(chrono::Local::now().format("%H%M%S%3f").to_string());
    std::fs::create_dir_all(&tmp)?;
    let res = (|| {
        let mut list = String::new();
        let mut kills = vec![];
        let mut at = 0.0;
        for (i, s) in cut.shots.iter().enumerate() {
            list += &format!("file '{i:04}.mkv'\n");
            kills.push(at + s.hit);
            at += s.frames as f64 / 60.0;
        }
        // Drei Schnitte gleichzeitig; der erste Fehler oder „Abbrechen“ stoppt die übrigen
        let (next, stop) = (AtomicUsize::new(0), AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<Result<()>>();
        std::thread::scope(|sc| -> Result<()> {
            for _ in 0..3 {
                let (tx, next, stop, cut, tmp) = (tx.clone(), &next, &stop, &cut, &tmp);
                sc.spawn(move || loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(s) = cut.shots.get(i).filter(|_| !stop.load(Ordering::SeqCst)) else { break };
                    let r = render_shot(s, &src[s.src], w, h, crop, &tmp.join(format!("{i:04}.mkv")));
                    if tx.send(r).is_err() {
                        break;
                    }
                });
            }
            drop(tx);
            let mut done = 0;
            let mut res = Ok(());
            for r in rx {
                done += 1;
                progress(0.05 + 0.75 * done as f64 / cut.shots.len() as f64, &format!("Schnitt {done} von {}", cut.shots.len()));
                let r = if cancelled() { Err(anyhow!("Abgebrochen")) } else { r };
                if r.is_err() && res.is_ok() {
                    res = r;
                    stop.store(true, Ordering::SeqCst);
                }
            }
            res
        })?;
        std::fs::write(tmp.join("liste.txt"), list)?;
        progress(0.82, "Musik und Titel");
        let total = cut.total;
        let mut a: Vec<String> = vec!["-f".into(), "concat".into(), "-safe".into(), "0".into(), "-i".into(), tmp.join("liste.txt").to_string_lossy().into()];
        let mut fc = format!("[0:a]acompressor=threshold=-28dB:ratio=5:attack=3:release=150,loudnorm=I=-27:TP=-4:LRA=7,aresample=48000,volume={:.3}[g];", job.game_vol);
        fc += &format!("aevalsrc='0.7*sin(2*PI*(38+30*exp(-9*t))*t)*exp(-2.6*t)':d=2:s=48000,aformat=channel_layouts=stereo,adelay={0}|{0}[sub];", (cut.drop_at * 1000.0) as u64);
        if let Some(m) = &job.music {
            a.extend(["-stream_loop".into(), "-1".into(), "-ss".into(), format!("{:.3}", cut.music_from), "-i".into(), m.to_string_lossy().into()]);
            fc += &format!("[1:a]aresample=48000,aformat=channel_layouts=stereo,volume={:.3},atrim=0:{total:.3},afade=t=in:d=0.25[m];[g][m][sub]amix=inputs=3:duration=first:normalize=0", job.music_vol * ana.gain);
        } else {
            fc += "[g][sub]amix=inputs=2:duration=first:normalize=0";
        }
        fc += &format!(",afade=t=out:st={:.3}:d=1,loudnorm=I=-14:TP=-1.5:LRA=9,aresample=48000[ao];", total - 1.0);
        let fade = format!("fade=t=out:st={:.3}:d=0.6", total - 0.6);
        if job.tall {
            let font = tmp.join("schrift.ttf");
            std::fs::write(&font, include_bytes!("../assets/chakra-petch-700.ttf"))?;
            // Die Schrift kennt keine Emojis
            let title: String = job.title.chars().filter(|c| (*c as u32) < 0x2190).collect();
            let title = title.trim();
            std::fs::write(tmp.join("titel.txt"), title)?;
            std::fs::write(tmp.join("link.txt"), "discord.gg/zenocity")?;
            let (font, title_file, link) = (filter_path(&font), filter_path(&tmp.join("titel.txt")), filter_path(&tmp.join("link.txt")));
            let size = (1000.0 / (0.62 * title.chars().count().max(1) as f64)).clamp(34.0, 92.0) as u32;
            let text = |file: &str, size: u32, y: &str| format!("drawtext=fontfile='{font}':textfile='{file}':expansion=none:fontsize={size}:fontcolor=white:borderw=5:bordercolor=black@0.7:x=(w-tw)/2:y={y}");
            fc += &format!(
                "[0:v]split[q][b];[b]scale=270:480:force_original_aspect_ratio=increase,crop=270:480,boxblur=14:2,eq=brightness=-0.10:saturation=1.3,scale=1080:1920[bg];\
                 [bg][q]overlay=0:300,drawbox=0:296:1080:4:0xC300FF:fill,drawbox=0:1380:1080:4:0xC300FF:fill,{}{},{fade}[vo]",
                if title.is_empty() { String::new() } else { text(&title_file, size, "190-th/2") + "," },
                text(&link, 58, "1450"),
            );
        } else {
            fc += &format!("[0:v]{fade}[vo]");
        }
        a.extend(["-filter_complex".into(), fc, "-map".into(), "[vo]".into(), "-map".into(), "[ao]".into()]);
        std::fs::create_dir_all(out_dir)?;
        let dst = crate::recorder::free_name(out_dir, &format!("montage_{}", chrono::Local::now().format("%Y-%m-%d_%H-%M-%S")), "mp4");
        let part = dst.with_extension("part.mp4");
        let mut after: Vec<String> = ["-maxrate", if h > 1080 { "40M" } else { "20M" }, "-bufsize", "40M", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-ar", "48000", "-t", &format!("{total:.3}"), "-movflags", "+faststart"]
            .map(String::from)
            .to_vec();
        after.push(part.to_string_lossy().into());
        ff::encode(&a, 20, &after)?;
        std::fs::rename(&part, &dst)?;
        progress(1.0, "Fertig");
        Ok(Done { path: dst, kills })
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schnitte_liegen_auf_dem_takt() {
        let s = |kills: Vec<f64>| Source { path: "x.mp4".into(), kills, audio: true };
        let a = Analysis { bpm: 128.0, downbeats: vec![], drop: Some(15.0), gain: 1.0 };
        let c = plan(&[s(vec![10.0]), s(vec![0.3, 0.9, 8.0]), s(vec![10.0])], &a);
        assert_eq!(c.shots.len(), 4);
        assert!((c.music_from + c.drop_at - 15.0).abs() < 1e-9);
        let mut pos = 0;
        for (i, s) in c.shots.iter().enumerate() {
            assert!(s.from >= 0.0);
            pos += s.frames;
            if i < 3 {
                let want = (c.drop_at + i as f64 * a.bar()) * 60.0;
                assert!((pos as f64 - want).abs() <= 1.0, "Schnitt {i}");
            }
        }
    }
}

//! Dauerpuffer wie NVIDIA Instant Replay: ein FFmpeg-Prozess nimmt den ganzen Bildschirm in
//! 1-Sekunden-Stücken auf und liefert nebenbei 10 Bilder/s für die Kill-Erkennung.
//! Clips und Aufnahmen werden aus den Stücken ohne Neu-Encodieren zusammengesetzt.
use crate::config::{self, Config};
use crate::detect::{self, Detector, Event, Img, Ocr, Text};
use crate::{audio, ff, win};
use anyhow::{anyhow, bail, Result};
use chrono::{DateTime, Local};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum Note {
    Status,
    Kill,
    Saved(Saved),
    Error(String),
}

#[derive(Clone, Debug)]
pub struct Saved {
    pub path: PathBuf,
    pub kills: Vec<f64>,
    pub deaths: Vec<f64>,
}

#[derive(Default)]
struct Live {
    now: f64,
    kills: Vec<f64>,
    deaths: Vec<f64>,
    ended: bool,
    /// Bereiche, die gerade gespeichert werden und nicht aufgeräumt werden dürfen.
    holds: Vec<(u64, f64)>,
}

struct Session {
    dir: PathBuf,
    live: Mutex<Live>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    n: u32,
    start: f64,
    end: f64,
}

impl Session {
    fn pieces(&self) -> Vec<Piece> {
        std::fs::read_to_string(self.dir.join("liste.csv")).map(|s| parse_list(&s)).unwrap_or_default()
    }

    fn file(&self, n: u32) -> PathBuf {
        self.dir.join(format!("{n:06}.ts"))
    }
}

fn parse_list(s: &str) -> Vec<Piece> {
    s.lines()
        .filter_map(|l| {
            let mut f = l.trim().split(',');
            let n = f.next()?.strip_suffix(".ts")?.parse().ok()?;
            Some(Piece { n, start: f.next()?.parse().ok()?, end: f.next()?.parse().ok()? })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Auto {
    start: f64,
    end: f64,
    first: f64,
}

#[derive(Default)]
struct State {
    session: Option<Arc<Session>>,
    record_from: Option<(f64, Instant)>,
    waiting: bool,
    width: u32,
    height: u32,
    reload: bool,
}

#[derive(Serialize, Clone)]
pub struct Status {
    pub buffer: bool,
    pub waiting: bool,
    pub recording: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub kills: usize,
}

pub struct Recorder {
    cfg: Arc<Mutex<Config>>,
    st: Mutex<State>,
    note: Arc<dyn Fn(Note) + Send + Sync>,
    next_hold: AtomicU64,
    quit: AtomicBool,
}

fn ring_root() -> PathBuf {
    config::cache().join("puffer")
}

fn stamp(when: DateTime<Local>) -> String {
    when.format("%Y-%m-%d_%H-%M-%S").to_string()
}

pub fn free_name(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let mut p = dir.join(format!("{base}.{ext}"));
    let mut i = 2;
    while p.exists() {
        p = dir.join(format!("{base}_{i}.{ext}"));
        i += 1;
    }
    p
}

struct Plan {
    args: Vec<String>,
    w: u32,
    h: u32,
}

fn capture_plan(cfg: &Config, mon: &win::Monitor, enc: &str) -> Plan {
    let scaled = cfg.height != 0 && cfg.height != mon.height;
    let (w, h) = if scaled {
        (((mon.width as f64 * cfg.height as f64 / mon.height as f64 / 2.0).round() as u32) * 2, cfg.height)
    } else {
        (mon.width, mon.height)
    };
    let cur = cfg.cursor as u8;
    let src = if scaled {
        format!("gfxcapture=hmonitor={}:max_framerate={}:width={w}:height={h}:resize_mode=scale:scale_mode=bicubic:capture_cursor={cur},fps={}", mon.handle, cfg.fps, cfg.fps)
    } else {
        format!("ddagrab=output_idx={}:framerate={}:draw_mouse={cur}", mon.index, cfg.fps)
    };
    let to_enc = if matches!(enc, "h264_nvenc" | "h264_amf") { "null" } else { "hwdownload,format=bgra,scale=out_color_matrix=bt709:out_range=tv,format=nv12" };
    let [x, y, dw, dh] = detect::region_px(w, h);
    let graph = format!("{src},split[a][b];[a]{to_enc}[v];[b]fps={},hwdownload,format=bgra,crop={dw}:{dh}:{x}:{y}[d]", detect::FPS);
    let q = [27, 23, 19][cfg.quality as usize - 1];
    let max = (w as f64 * h as f64 * cfg.fps as f64 * [0.09, 0.16, 0.3][cfg.quality as usize - 1] / 1000.0) as u64;
    let mut a: Vec<String> = ["-hide_banner", "-v", "error", "-y", "-f", "s16le", "-ar", "48000", "-ac", "2", "-probesize", "32", "-analyzeduration", "0", "-i", "pipe:0", "-filter_complex"]
        .map(String::from)
        .to_vec();
    a.push(graph);
    a.extend(["-map", "[v]", "-map", "0:a"].map(String::from));
    a.extend(ff::quality(enc, q));
    let gop = cfg.fps.to_string();
    a.extend(["-maxrate", &format!("{max}k"), "-bufsize", &format!("{}k", max * 2), "-g", &gop, "-bf", "0"].map(String::from));
    if enc == "h264_nvenc" {
        a.extend(["-forced-idr", "1"].map(String::from));
    }
    a.extend(
        [
            "-force_key_frames", "expr:gte(t,n_forced*1)", "-c:a", "aac", "-b:a", "192k", "-f", "segment", "-segment_time", "1", "-segment_format", "mpegts",
            "-segment_list", "liste.csv", "-segment_list_type", "csv", "-segment_list_size", "0", "%06d.ts", "-map", "[d]", "-f", "rawvideo", "pipe:1",
        ]
        .map(String::from),
    );
    Plan { args: a, w, h }
}

impl Recorder {
    pub fn start(cfg: Arc<Mutex<Config>>, note: Arc<dyn Fn(Note) + Send + Sync>) -> Arc<Self> {
        let _ = std::fs::remove_dir_all(ring_root());
        let r = Arc::new(Recorder { cfg, st: Mutex::default(), note, next_hold: AtomicU64::new(1), quit: AtomicBool::new(false) });
        let me = r.clone();
        std::thread::spawn(move || me.supervise());
        r
    }

    pub fn status(&self) -> Status {
        let st = self.st.lock().unwrap();
        Status {
            buffer: st.session.is_some(),
            waiting: st.waiting,
            recording: st.record_from.map(|r| r.1.elapsed().as_secs()),
            width: st.width,
            height: st.height,
            kills: st.session.as_ref().map(|s| s.live.lock().unwrap().kills.len()).unwrap_or(0),
        }
    }

    /// Neue Einstellungen übernehmen – während einer Aufnahme erst nach dem Stopp.
    pub fn reload(&self) {
        self.st.lock().unwrap().reload = true;
    }

    pub fn shutdown(&self) {
        if self.st.lock().unwrap().record_from.is_some() {
            if let Ok(h) = self.stop_record() {
                let _ = h.join();
            }
        }
        self.quit.store(true, Ordering::Relaxed);
        let until = Instant::now() + Duration::from_secs(8);
        while self.st.lock().unwrap().session.is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = std::fs::remove_dir_all(ring_root());
    }

    fn supervise(self: Arc<Self>) {
        let mut fails = 0;
        let mut told = String::new();
        while !self.quit.load(Ordering::Relaxed) {
            let cfg = self.cfg.lock().unwrap().clone();
            let on = cfg.replay_on && (!cfg.only_fivem || win::game_running());
            {
                let mut st = self.st.lock().unwrap();
                st.reload = false;
                st.waiting = cfg.replay_on && !on;
            }
            if !on {
                (self.note)(Note::Status);
                for _ in 0..20 {
                    if self.quit.load(Ordering::Relaxed) || self.st.lock().unwrap().reload {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            }
            let began = Instant::now();
            let res = self.capture(&cfg);
            self.finish_session();
            (self.note)(Note::Status);
            if let Err(e) = res {
                let msg = e.to_string();
                if msg != told {
                    (self.note)(Note::Error(format!("Aufnahme unterbrochen: {msg}")));
                    told = msg;
                }
                fails = if began.elapsed() > Duration::from_secs(20) { 0 } else { (fails + 1).min(5) };
                std::thread::sleep(Duration::from_millis(500 + 1500 * fails));
            } else {
                told.clear();
                fails = 0;
            }
        }
    }

    /// Läuft gerade eine Aufnahme und die Sitzung endet, wird sie bis dahin gesichert.
    fn finish_session(self: &Arc<Self>) {
        let mut st = self.st.lock().unwrap();
        let Some(s) = st.session.take() else { return };
        let rec = st.record_from.take();
        drop(st);
        let end = {
            let mut l = s.live.lock().unwrap();
            l.ended = true;
            l.now
        };
        if let Some((from, _)) = rec {
            self.save(s.clone(), from, end, "aufnahme", end);
        }
        std::thread::spawn(move || {
            while !s.live.lock().unwrap().holds.is_empty() {
                std::thread::sleep(Duration::from_millis(500));
            }
            let _ = std::fs::remove_dir_all(&s.dir);
        });
    }

    fn capture(self: &Arc<Self>, cfg: &Config) -> Result<()> {
        let mons = win::monitors();
        let mon = mons.get(cfg.monitor as usize).or(mons.first()).ok_or_else(|| anyhow!("Kein Bildschirm gefunden"))?;
        let plan = capture_plan(cfg, mon, ff::encoder());
        let dir = ring_root().join(stamp(Local::now()) + &format!("-{}", self.next_hold.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        let mut child: Child = ff::command("ffmpeg", false)
            .args(&plan.args)
            .current_dir(&dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| anyhow!("FFmpeg nicht gefunden"))?;

        let stop = Arc::new(AtomicBool::new(false));
        let t0 = Arc::new(Mutex::new(None));
        let sound = {
            let (pipe, t0, stop) = (child.stdin.take().unwrap(), t0.clone(), stop.clone());
            let lv = audio::Levels { game: cfg.game_vol, mic: cfg.mic_vol, mic_on: cfg.mic_on };
            std::thread::spawn(move || audio::pump(pipe, lv, t0, stop))
        };
        let errs = child.stderr.take().unwrap();
        let errs = std::thread::spawn(move || {
            let mut last = String::new();
            for l in BufReader::new(errs).lines().map_while(Result::ok) {
                if !l.trim().is_empty() {
                    last = l;
                }
            }
            last
        });

        let session = Arc::new(Session { dir, live: Mutex::default() });
        let mut frames = child.stdout.take().unwrap();
        let res = self.watch(cfg, &plan, &session, &mut frames, &t0);

        stop.store(true, Ordering::Relaxed);
        drop(frames);
        let _ = child.kill();
        let _ = child.wait();
        let _ = sound.join();
        let msg = errs.join().unwrap_or_default();
        match res {
            Ok(true) => Ok(()),
            Ok(false) => bail!("{}", if msg.is_empty() { "FFmpeg wurde beendet".into() } else { msg }),
            Err(e) => Err(e),
        }
    }

    /// true = gewollt beendet, false = FFmpeg ist ausgestiegen
    fn watch(self: &Arc<Self>, cfg: &Config, plan: &Plan, session: &Arc<Session>, frames: &mut impl Read, t0: &Mutex<Option<Instant>>) -> Result<bool> {
        let [_, _, w, h] = detect::region_px(plan.w, plan.h);
        let mut det = Detector::new(plan.w, plan.h, cfg);
        let mut img = Img { w, h, px: vec![0; w * h * 4] };
        let always = std::env::var_os("KILLREAPER_IMMER").is_some();

        let (to_ocr, jobs) = mpsc::sync_channel::<(f64, Img, Img)>(1);
        let (from_ocr, texts) = mpsc::channel::<Text>();
        let full_h = plan.h as usize;
        std::thread::spawn(move || {
            let Ok(ocr) = Ocr::new() else { return };
            while let Ok((t, a, b)) = jobs.recv() {
                if from_ocr.send(detect::read_text(&ocr, t, &a, &b, full_h)).is_err() {
                    break;
                }
            }
        });

        let mut auto: Option<Auto> = None;
        let (mut n, mut front) = (0u64, false);
        let mut pruned = 0u32;
        loop {
            if frames.read_exact(&mut img.px).is_err() {
                return Ok(false);
            }
            if n == 0 {
                *t0.lock().unwrap() = Some(Instant::now() - audio::FIRST_FRAME_DELAY);
                let mut st = self.st.lock().unwrap();
                st.session = Some(session.clone());
                (st.width, st.height) = (plan.w, plan.h);
                drop(st);
                (self.note)(Note::Status);
            }
            let t = n as f64 / detect::FPS;
            session.live.lock().unwrap().now = t;
            if n % 5 == 0 {
                front = always || win::game_in_front();
            }
            let mut events: Vec<Event> = vec![];
            if front {
                events.extend(det.frame(t, &img));
                if n % 4 == 0 {
                    let (a, b) = det.text_parts(&img);
                    let _ = to_ocr.try_send((t, a, b));
                }
            }
            while let Ok(r) = texts.try_recv() {
                events.extend(det.text(&r));
            }
            for e in events {
                let at = match e {
                    Event::Kill(at) => {
                        session.live.lock().unwrap().kills.push(at);
                        (self.note)(Note::Kill);
                        at
                    }
                    Event::Death(at) => {
                        session.live.lock().unwrap().deaths.push(at);
                        if !cfg.clip_deaths {
                            continue;
                        }
                        at
                    }
                };
                if !cfg.auto_clip {
                    continue;
                }
                match &mut auto {
                    Some(a) if at <= a.end => a.end = a.end.max(at + cfg.post_s),
                    _ => {
                        if let Some(a) = auto.take() {
                            self.save(session.clone(), a.start, a.end, "auto", a.first);
                        }
                        auto = Some(Auto { start: (at - cfg.pre_s).max(0.0), end: at + cfg.post_s, first: at });
                    }
                }
            }
            if let Some(a) = auto {
                if t >= a.end || a.end - a.start > keep_seconds(cfg) - 10.0 {
                    self.save(session.clone(), a.start, a.end.min(t.max(a.first + 1.0)), "auto", a.first);
                    auto = None;
                }
            }

            if n % 20 == 0 && n > 0 {
                let rec = self.st.lock().unwrap().record_from.map(|r| r.0);
                let hold = session.live.lock().unwrap().holds.iter().map(|x| x.1).fold(f64::MAX, f64::min);
                let mut keep = (t - keep_seconds(cfg)).min(hold);
                if let Some(r) = rec {
                    keep = keep.min(r - 2.0);
                }
                for p in session.pieces() {
                    if p.n >= pruned && p.end < keep {
                        let _ = std::fs::remove_file(session.file(p.n));
                        pruned = p.n + 1;
                    }
                }
            }
            if n % 100 == 0 {
                let low = win::free_bytes(&session.dir).min(win::free_bytes(&cfg.output)) < 2 << 30;
                if low && self.st.lock().unwrap().record_from.is_some() {
                    (self.note)(Note::Error("Festplatte fast voll – Aufnahme gestoppt und gespeichert.".into()));
                    let _ = self.stop_record();
                }
            }
            if n % 5 == 0 {
                let quit = self.quit.load(Ordering::Relaxed);
                let st = self.st.lock().unwrap();
                let gone = cfg.only_fivem && n % 50 == 0 && !win::game_running();
                if quit || (st.record_from.is_none() && auto.is_none() && (st.reload || gone)) {
                    return Ok(true);
                }
            }
            n += 1;
        }
    }

    fn session(&self) -> Result<Arc<Session>> {
        self.st.lock().unwrap().session.clone().ok_or_else(|| anyhow!("Der Puffer läuft gerade nicht"))
    }

    /// Die letzten Sekunden sichern (Hotkey).
    pub fn clip_now(self: &Arc<Self>) -> Result<()> {
        let s = self.session()?;
        let now = s.live.lock().unwrap().now;
        let len = self.cfg.lock().unwrap().replay_s as f64;
        self.save(s, (now - len).max(0.0), now, "clip", now);
        Ok(())
    }

    pub fn toggle_record(self: &Arc<Self>) -> Result<bool> {
        if self.st.lock().unwrap().record_from.is_some() {
            self.stop_record()?;
            return Ok(false);
        }
        let s = self.session()?;
        let now = s.live.lock().unwrap().now;
        self.st.lock().unwrap().record_from = Some((now, Instant::now()));
        (self.note)(Note::Status);
        Ok(true)
    }

    fn stop_record(&self) -> Result<std::thread::JoinHandle<()>> {
        let (s, from) = {
            let mut st = self.st.lock().unwrap();
            let s = st.session.clone().ok_or_else(|| anyhow!("Der Puffer läuft gerade nicht"))?;
            (s, st.record_from.take().ok_or_else(|| anyhow!("Es läuft keine Aufnahme"))?.0)
        };
        let now = s.live.lock().unwrap().now;
        (self.note)(Note::Status);
        Ok(self.save(s, from, now, "aufnahme", from))
    }

    fn save(&self, s: Arc<Session>, start: f64, end: f64, kind: &'static str, first: f64) -> std::thread::JoinHandle<()> {
        let id = self.next_hold.fetch_add(1, Ordering::Relaxed);
        let when = {
            let mut l = s.live.lock().unwrap();
            l.holds.push((id, start - 2.0));
            Local::now() - chrono::Duration::milliseconds(((l.now - first).max(0.0) * 1000.0) as i64)
        };
        let out = self.cfg.lock().unwrap().output.clone();
        let note = self.note.clone();
        std::thread::spawn(move || {
            let r = build(&s, start, end, kind, when, &out);
            s.live.lock().unwrap().holds.retain(|h| h.0 != id);
            note(match r {
                Ok(v) => Note::Saved(v),
                Err(e) => Note::Error(format!("Clip nicht gespeichert: {e}")),
            });
        })
    }
}

fn keep_seconds(cfg: &Config) -> f64 {
    (cfg.replay_s as f64).max(cfg.pre_s + cfg.post_s + 60.0) + 8.0
}

fn build(s: &Session, start: f64, end: f64, kind: &str, when: DateTime<Local>, out: &Path) -> Result<Saved> {
    let until = Instant::now() + Duration::from_secs(8);
    let pieces = loop {
        let p = s.pieces();
        let ended = s.live.lock().unwrap().ended;
        if p.last().is_some_and(|x| x.end >= end) || ended || Instant::now() > until {
            break p;
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    let use_: Vec<Piece> = pieces.into_iter().filter(|p| p.end > start && p.start < end && s.file(p.n).is_file()).collect();
    let first = use_.first().ok_or_else(|| anyhow!("Im Puffer ist noch nichts"))?.start;
    let last = use_.last().unwrap().end;
    // Eine späte Meldung kann noch zu diesem Bereich gehören – Liste erst jetzt lesen.
    let (kills, deaths) = {
        let l = s.live.lock().unwrap();
        let cut = |v: &[f64]| {
            let mut v: Vec<f64> = v.iter().filter(|k| **k >= first && **k < last).map(|k| ((k - first) * 1000.0).round() / 1000.0).collect();
            v.sort_by(f64::total_cmp);
            v
        };
        (cut(&l.kills), cut(&l.deaths))
    };
    std::fs::create_dir_all(out)?;
    let label = match (kind, kills.len()) {
        ("auto", 0) => "tod".into(),
        ("auto", 1) => "kill".into(),
        ("auto", n) => format!("kill{n}"),
        (k, _) => k.to_string(),
    };
    let dst = free_name(out, &format!("{label}_{}", stamp(when)), "mp4");
    let tmp = dst.with_extension("part.mp4");
    let mut child = ff::command("ffmpeg", true)
        .args(["-v", "error", "-y", "-f", "mpegts", "-i", "pipe:0", "-map", "0", "-c", "copy", "-movflags", "+faststart"])
        .arg(&tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    {
        let mut pipe = child.stdin.take().unwrap();
        for p in &use_ {
            let mut f = std::fs::File::open(s.file(p.n))?;
            if std::io::copy(&mut f, &mut pipe).is_err() {
                break;
            }
        }
        let _ = pipe.flush();
    }
    if !child.wait()?.success() {
        let _ = std::fs::remove_file(&tmp);
        bail!("Zusammensetzen fehlgeschlagen");
    }
    std::fs::rename(&tmp, &dst)?;
    Ok(Saved { path: dst, kills, deaths })
}

/// Ganzer Bildschirm als PNG in voller Auflösung.
pub fn screenshot(cfg: &Config) -> Result<PathBuf> {
    let dir = cfg.output.join("Bilder");
    std::fs::create_dir_all(&dir)?;
    let dst = free_name(&dir, &format!("bild_{}", stamp(Local::now())), "png");
    let g = format!("ddagrab=output_idx={}:framerate=30:draw_mouse=0,hwdownload,format=bgra,format=rgb24", cfg.monitor);
    let mut a: Vec<String> = ["-f", "lavfi", "-i", &g, "-frames:v", "1", "-update", "1"].map(String::from).to_vec();
    a.push(dst.to_string_lossy().into());
    ff::run(&a)?;
    Ok(dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liste_lesen() {
        let p = parse_list("000000.ts,0.000000,1.000000\n000001.ts,1.000000,2.000000\n00000");
        assert_eq!(p, vec![Piece { n: 0, start: 0.0, end: 1.0 }, Piece { n: 1, start: 1.0, end: 2.0 }]);
    }

    /// Echte Aufnahme: Puffer starten, Aufnahme und Clip sichern. `cargo test -- --ignored aufnahme`
    #[test]
    #[ignore]
    fn aufnahme_echt() {
        let base = std::env::temp_dir().join("killreaper-test");
        std::env::set_var("KILLREAPER_DATEN", &base);
        for height in [0, 720, 1440] {
            let cfg = Config { output: base.join("out"), height, replay_s: 15, ..Config::default() };
            let (tx, rx) = mpsc::channel();
            let tx = Mutex::new(tx);
            let r = Recorder::start(Arc::new(Mutex::new(cfg)), Arc::new(move |n| {
                let _ = tx.lock().unwrap().send(n);
            }));
            let until = Instant::now() + Duration::from_secs(10);
            while !r.status().buffer && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
            std::thread::sleep(Duration::from_secs(3));
            assert!(r.toggle_record().unwrap());
            std::thread::sleep(Duration::from_secs(4));
            assert!(!r.toggle_record().unwrap());
            r.clip_now().unwrap();
            let mut saved = vec![];
            while saved.len() < 2 {
                match rx.recv_timeout(Duration::from_secs(10)).expect("nichts gespeichert") {
                    Note::Saved(s) => saved.push(s),
                    Note::Error(e) => panic!("{e}"),
                    _ => {}
                }
            }
            for s in &saved {
                let i = ff::probe(&s.path).unwrap();
                println!("{} {:?}", s.path.display(), i);
                assert!(i.audio && i.duration > 3.5 && i.duration < 10.0);
                assert!(height == 0 || i.height == height);
            }
            r.shutdown();
            assert!(!ring_root().exists());
        }
    }
}

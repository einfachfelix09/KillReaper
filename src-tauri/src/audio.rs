//! PC-Ton (Loopback) und Mikrofon mischen und taktgenau als PCM an FFmpeg liefern.
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream};
use std::collections::VecDeque;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const RATE: u32 = 48_000;
/// So viel Ton liegt als Puffer bereit, bevor eine Quelle hörbar wird.
const PRIME: usize = RATE as usize * 40 / 1000;
const MAX: usize = RATE as usize * 250 / 1000;
/// Mehr Rückstand als das wird übersprungen, sonst hinkt der Ton dauerhaft hinterher.
const SLACK: usize = RATE as usize * 40 / 1000;
/// Das erste Bild kommt über den 10-fps-Zweig später an, als es aufgenommen wurde (gemessen, abzüglich PRIME).
pub const FIRST_FRAME_DELAY: Duration = Duration::from_millis(125);

#[derive(Default)]
struct Buf {
    data: VecDeque<[f32; 2]>,
    primed: bool,
}

struct Source {
    _stream: Stream,
    buf: Arc<Mutex<Buf>>,
    broken: Arc<AtomicBool>,
    name: String,
}

struct Resampler {
    step: f64,
    pos: f64,
    last: [f32; 2],
}

impl Resampler {
    fn push(&mut self, input: &[f32], ch: usize, out: &mut VecDeque<[f32; 2]>) {
        for f in input.chunks_exact(ch) {
            let cur = [f[0], if ch > 1 { f[1] } else { f[0] }];
            while self.pos < 1.0 {
                let p = self.pos as f32;
                out.push_back([self.last[0] + (cur[0] - self.last[0]) * p, self.last[1] + (cur[1] - self.last[1]) * p]);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.last = cur;
        }
    }
}

fn open(dev: Device, loopback: bool) -> Result<Source> {
    let conf = if loopback { dev.default_output_config()? } else { dev.default_input_config()? };
    let ch = conf.channels() as usize;
    let buf = Arc::new(Mutex::new(Buf::default()));
    let broken = Arc::new(AtomicBool::new(false));
    let mut rs = Resampler { step: conf.sample_rate().0 as f64 / RATE as f64, pos: 0.0, last: [0.0; 2] };
    let (b, br) = (buf.clone(), broken.clone());
    let mut feed = move |d: &[f32]| {
        let mut g = b.lock().unwrap();
        rs.push(d, ch, &mut g.data);
        let over = g.data.len().saturating_sub(MAX);
        g.data.drain(..over);
    };
    let err = move |_| br.store(true, Ordering::Relaxed);
    let sc = conf.config();
    let stream = match conf.sample_format() {
        SampleFormat::F32 => dev.build_input_stream(&sc, move |d: &[f32], _: &_| feed(d), err, None)?,
        SampleFormat::I16 => dev.build_input_stream(
            &sc,
            move |d: &[i16], _: &_| feed(&d.iter().map(|s| *s as f32 / 32768.0).collect::<Vec<_>>()),
            err,
            None,
        )?,
        SampleFormat::I32 => dev.build_input_stream(
            &sc,
            move |d: &[i32], _: &_| feed(&d.iter().map(|s| *s as f32 / 2147483648.0).collect::<Vec<_>>()),
            err,
            None,
        )?,
        f => return Err(anyhow!("Tonformat {f} wird nicht unterstützt")),
    };
    stream.play()?;
    Ok(Source { _stream: stream, buf, broken, name: dev.name().unwrap_or_default() })
}

fn default_device(loopback: bool) -> Option<Device> {
    let host = cpal::default_host();
    if loopback { host.default_output_device() } else { host.default_input_device() }
}

/// Hält eine Quelle am aktuellen Standardgerät (Headset ein-/ausstecken).
fn refresh(slot: &mut Option<Source>, loopback: bool, wanted: bool) {
    if !wanted {
        *slot = None;
        return;
    }
    let Some(dev) = default_device(loopback) else {
        *slot = None;
        return;
    };
    let name = dev.name().unwrap_or_default();
    if slot.as_ref().is_some_and(|s| s.name == name && !s.broken.load(Ordering::Relaxed)) {
        return;
    }
    *slot = open(dev, loopback).ok();
}

fn mix(src: &Option<Source>, vol: f32, out: &mut [[f32; 2]]) {
    let Some(s) = src else { return };
    let mut b = s.buf.lock().unwrap();
    if !b.primed {
        if b.data.len() < PRIME.max(out.len()) {
            return;
        }
        b.primed = true;
    }
    for o in out.iter_mut() {
        match b.data.pop_front() {
            Some(x) => {
                o[0] += x[0] * vol;
                o[1] += x[1] * vol;
            }
            None => {
                b.primed = false;
                break;
            }
        }
    }
}

pub struct Levels {
    pub game: f32,
    pub mic: f32,
    pub mic_on: bool,
}

/// Vorlauf an Stille, damit FFmpeg den Ton-Eingang öffnen kann, bevor das erste Bild da ist.
pub const LEAD: usize = RATE as usize / 10;

/// Läuft, bis FFmpeg die Leitung schließt. `video_start` wird gesetzt, sobald das erste Bild ankommt.
pub fn pump(mut out: impl Write, levels: Levels, video_start: Arc<Mutex<Option<Instant>>>, stop: Arc<AtomicBool>) {
    let (mut game, mut mic) = (None, None);
    refresh(&mut game, true, levels.game > 0.0);
    refresh(&mut mic, false, levels.mic_on);
    if out.write_all(&vec![0u8; LEAD * 4]).is_err() {
        return;
    }
    let mut sent = LEAD as u64;
    let mut checked = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(10));
        if checked.elapsed() > Duration::from_secs(3) {
            checked = Instant::now();
            refresh(&mut game, true, levels.game > 0.0);
            refresh(&mut mic, false, levels.mic_on);
        }
        let Some(t0) = *video_start.lock().unwrap() else { continue };
        let due = (t0.elapsed().as_secs_f64() * RATE as f64) as u64;
        let behind = sent < due;
        while sent < due {
            let n = (due - sent).min(RATE as u64 / 50) as usize;
            let mut block = vec![[0f32; 2]; n];
            mix(&game, levels.game, &mut block);
            mix(&mic, levels.mic, &mut block);
            let mut bytes = Vec::with_capacity(n * 4);
            for f in &block {
                for s in f {
                    bytes.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
                }
            }
            if out.write_all(&bytes).is_err() {
                return;
            }
            sent += n as u64;
        }
        if behind {
            for s in [&game, &mic].into_iter().flatten() {
                let mut b = s.buf.lock().unwrap();
                if b.data.len() > PRIME + SLACK {
                    let over = b.data.len() - PRIME;
                    b.data.drain(..over);
                }
            }
        }
    }
}

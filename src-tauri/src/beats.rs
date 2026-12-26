//! Musik-Analyse (aus KillClip übernommen): Tempo, Beats, Taktanfänge, Drop und Lautheit.
use crate::ff;
use anyhow::{bail, Result};
use rustfft::{num_complex::Complex, FftPlanner};
use std::path::Path;

const SR: usize = 22050;
const HOP: usize = 512;
const NFFT: usize = 2048;
const FPS: f64 = SR as f64 / HOP as f64;

#[derive(Clone, Debug)]
pub struct Analysis {
    pub bpm: f64,
    pub downbeats: Vec<f64>,
    pub drop: Option<f64>,
    pub gain: f64,
}

impl Analysis {
    pub fn bar(&self) -> f64 {
        240.0 / self.bpm
    }

    /// Ohne Musik: ruhiges Raster mit 120 BPM.
    pub fn silent() -> Self {
        Analysis { bpm: 120.0, downbeats: (0..600).map(|i| i as f64 * 2.0).collect(), drop: Some(4.0), gain: 0.0 }
    }
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

fn onsets(spec: &[Vec<f32>], hi: usize) -> Vec<f64> {
    let mut flux = vec![0.0];
    for w in spec.windows(2) {
        flux.push((0..hi).map(|k| ((1.0 + w[1][k] * 10.0).ln() - (1.0 + w[0][k] * 10.0).ln()).max(0.0) as f64).sum());
    }
    let n = flux.len();
    let level: Vec<f64> = (0..n).map(|i| flux[i.saturating_sub(8)..(i + 8).min(n)].iter().sum::<f64>() / 16.0).collect();
    let mut out: Vec<f64> = flux.iter().zip(&level).map(|(f, l)| (f - l).max(0.0)).collect();
    let max = out.iter().cloned().fold(0.0, f64::max);
    if max > 0.0 {
        out.iter_mut().for_each(|v| *v /= max);
    }
    out
}

fn tempo(env: &[f64]) -> f64 {
    let m = mean(env);
    let e: Vec<f64> = env.iter().map(|v| v - m).collect();
    let ac = |lag: usize| -> f64 { if lag >= e.len() { 0.0 } else { e[lag..].iter().zip(&e).map(|(a, b)| a * b).sum() } };
    let (lo, hi) = ((60.0 * FPS / 190.0).ceil() as usize, (60.0 * FPS / 70.0).floor() as usize);
    let score = |lag: usize| {
        let bpm = 60.0 * FPS / lag as f64;
        ac(lag) * (-0.5 * ((bpm / 130.0).log2() / 0.9).powi(2)).exp()
    };
    let best = (lo..=hi).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
    let (a, b, c) = (ac(best - 1), ac(best), ac(best + 1));
    let den = a - 2.0 * b + c;
    let shift = if den.abs() > 1e-9 { (0.5 * (a - c) / den).clamp(-1.0, 1.0) } else { 0.0 };
    60.0 * FPS / (best as f64 + shift)
}

fn track(env: &[f64], bpm: f64) -> Vec<usize> {
    let period = 60.0 * FPS / bpm;
    let n = env.len();
    let (lo, hi) = ((period / 2.0).round() as usize, (period * 2.0).round() as usize);
    let mut score = env.to_vec();
    let mut back = vec![usize::MAX; n];
    for t in hi..n {
        let (mut best, mut from) = (f64::MIN, 0);
        for o in lo..=hi {
            let s = score[t - o] - 100.0 * (o as f64 / period).ln().powi(2);
            if s > best {
                best = s;
                from = t - o;
            }
        }
        score[t] = env[t] + best;
        back[t] = from;
    }
    let mut t = (n.saturating_sub(hi)..n).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
    let mut out = vec![];
    loop {
        out.push(t);
        if back[t] == usize::MAX {
            break;
        }
        t = back[t];
    }
    out.reverse();
    out
}

pub fn analyze(path: &Path) -> Result<Analysis> {
    let mut a: Vec<String> = vec!["-i".into(), path.to_string_lossy().into()];
    a.extend(["-vn", "-ac", "1", "-ar", "22050", "-f", "f32le", "-"].map(String::from));
    let raw = ff::run(&a)?;
    let y: Vec<f32> = raw.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    analyze_samples(&y)
}

fn analyze_samples(y: &[f32]) -> Result<Analysis> {
    if y.len() < SR * 10 {
        bail!("Die Musik ist kürzer als 10 Sekunden");
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(NFFT);
    let win: Vec<f32> = (0..NFFT).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / (NFFT - 1) as f32).cos()).collect();
    let mut buf = vec![Complex::default(); NFFT];
    let spec: Vec<Vec<f32>> = (0..=(y.len() - NFFT) / HOP)
        .map(|f| {
            for (b, (s, w)) in buf.iter_mut().zip(y[f * HOP..].iter().zip(&win)) {
                *b = Complex::new(s * w, 0.0);
            }
            fft.process(&mut buf);
            buf[..NFFT / 2 + 1].iter().map(|c| c.norm()).collect()
        })
        .collect();
    let bass_bin = 150 * NFFT / SR;
    let env = onsets(&spec, NFFT / 2 + 1);
    let bass = onsets(&spec, bass_bin);
    let bpm = tempo(&env);
    let beats = track(&env, bpm);
    let phase = (0..4)
        .max_by(|a, b| {
            let s = |p: usize| mean(&beats.iter().skip(p).step_by(4).map(|f| bass[*f]).collect::<Vec<_>>());
            s(*a).total_cmp(&s(*b))
        })
        .unwrap();
    let bars: Vec<usize> = beats.iter().skip(phase).step_by(4).copied().collect();

    let rms: Vec<f64> = spec
        .iter()
        .map(|s| {
            let r = |v: &[f32]| (v.iter().map(|x| (x * x) as f64).sum::<f64>() / v.len() as f64).sqrt();
            r(&s[..bass_bin]) * 2.0 + r(s)
        })
        .collect();
    let mut e: Vec<f64> = bars
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let end = bars.get(i + 1).copied().unwrap_or((*f + (240.0 * FPS / bpm) as usize).min(rms.len()));
            mean(&rms[*f..end.max(*f)])
        })
        .collect();
    let peak = e.iter().cloned().fold(1e-9, f64::max);
    e.iter_mut().for_each(|v| *v /= peak);
    let bar = 240.0 / bpm;
    let mut drops: Vec<(f64, f64, f64)> = (2..e.len().saturating_sub(1))
        .filter_map(|i| {
            let (before, after) = (mean(&e[i - 2..i]), mean(&e[i..i + 2]));
            (after - before > 0.12 && after > 0.55).then(|| (bars[i] as f64 / FPS, (after - before) * after, after))
        })
        .collect();
    drops.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut picked: Vec<(f64, f64, f64)> = vec![];
    for d in drops {
        if picked.iter().all(|p| (d.0 - p.0).abs() > 4.0 * bar) {
            picked.push(d);
        }
    }
    let duration = y.len() as f64 / SR as f64;
    let early: Vec<_> = picked.iter().filter(|p| p.0 >= 5.0 && p.0 <= 0.6 * duration).collect();
    let top = early.iter().map(|p| p.2).fold(0.0, f64::max);
    let drop = early.iter().filter(|p| p.2 >= 0.8 * top).map(|p| p.0).min_by(f64::total_cmp);

    let mut loud: Vec<f64> = y.chunks_exact(SR).map(|c| (c.iter().map(|s| (s * s) as f64).sum::<f64>() / SR as f64).sqrt()).collect();
    loud.sort_by(f64::total_cmp);
    let level = 20.0 * (mean(&loud[loud.len() / 2..]) + 1e-9).log10();
    Ok(Analysis {
        bpm,
        downbeats: bars.iter().map(|f| *f as f64 / FPS).collect(),
        drop,
        gain: 10f64.powf((-18.0 - level) / 20.0).clamp(0.05, 4.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tempo_und_drop() {
        // 40 s mit 128 BPM, ab Takt 8 (15 s) setzt ein lauter Bass ein
        let beat = 60.0 / 128.0;
        let y: Vec<f32> = (0..SR * 40)
            .map(|i| {
                let t = i as f64 / SR as f64;
                let n = (t / beat).floor();
                let p = t - n * beat;
                let full = n >= 32.0;
                let one = n as i64 % 4 == 0;
                let kick = (2.0 * std::f64::consts::PI * 60.0 * p).sin() * (-p * 14.0).exp() * if full { if one { 0.9 } else { 0.5 } } else { 0.06 };
                let hat = ((i * 7919 % 1000) as f64 / 500.0 - 1.0) * (-p * 60.0).exp() * 0.15;
                (kick + hat) as f32
            })
            .collect();
        let a = analyze_samples(&y).unwrap();
        assert!((a.bpm - 128.0).abs() < 2.0, "{}", a.bpm);
        assert!((a.drop.unwrap() - 15.0).abs() < 0.2, "{:?}", a.drop);
    }
}

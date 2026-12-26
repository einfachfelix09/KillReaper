//! FFmpeg finden und aufrufen.
use anyhow::{anyhow, bail, Context, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL: u32 = 0x0000_4000;

pub fn tool(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let p = exe.with_file_name("bin").join(format!("{name}.exe"));
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from(format!("{name}.exe"))
}

pub fn command(name: &str, background: bool) -> Command {
    let mut c = Command::new(tool(name));
    c.creation_flags(NO_WINDOW | if background { BELOW_NORMAL } else { 0 });
    c
}

pub fn run(args: &[String]) -> Result<Vec<u8>> {
    let out = command("ffmpeg", true)
        .args(["-hide_banner", "-v", "error", "-y"])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("FFmpeg nicht gefunden")?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = text.trim().lines().rev().take(4).collect();
        bail!("FFmpeg: {}", tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
    }
    Ok(out.stdout)
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub audio: bool,
}

pub fn probe(path: &Path) -> Result<Info> {
    let out = command("ffprobe", true)
        .args(["-v", "error", "-show_entries", "format=duration:stream=codec_type,width,height", "-of", "json"])
        .arg(path)
        .stdin(Stdio::null())
        .output()
        .context("ffprobe nicht gefunden")?;
    let j: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let mut info = Info {
        duration: j["format"]["duration"].as_str().and_then(|s| s.parse().ok()).ok_or_else(|| anyhow!("Datei nicht lesbar"))?,
        ..Default::default()
    };
    for s in j["streams"].as_array().into_iter().flatten() {
        match s["codec_type"].as_str() {
            Some("video") if info.width == 0 => {
                info.width = s["width"].as_u64().unwrap_or(0) as u32;
                info.height = s["height"].as_u64().unwrap_or(0) as u32;
            }
            Some("audio") => info.audio = true,
            _ => {}
        }
    }
    Ok(info)
}

/// Schnellster H.264-Encoder, der auf diesem PC wirklich läuft.
pub fn encoder() -> &'static str {
    static ENC: OnceLock<&'static str> = OnceLock::new();
    ENC.get_or_init(|| {
        for e in ["h264_nvenc", "h264_amf", "h264_qsv"] {
            let args = ["-f", "lavfi", "-i", "color=black:s=640x360:d=0.2:r=30", "-c:v", e, "-f", "null", "-"].map(String::from);
            if run(&args).is_ok() {
                return e;
            }
        }
        "libx264"
    })
}

pub fn quality(enc: &str, q: u32) -> Vec<String> {
    let q = q.to_string();
    let v: Vec<&str> = match enc {
        "h264_nvenc" => vec!["-c:v", enc, "-preset", "p4", "-rc", "vbr", "-cq", &q, "-b:v", "0"],
        "h264_amf" => vec!["-c:v", enc, "-quality", "balanced", "-rc", "cqp", "-qp_i", &q, "-qp_p", &q],
        "h264_qsv" => vec!["-c:v", enc, "-preset", "faster", "-global_quality", &q],
        _ => vec!["-c:v", enc, "-preset", "veryfast", "-crf", &q],
    };
    v.into_iter().map(String::from).collect()
}

/// Encodiert mit der Grafikkarte und weicht bei Fehlern auf die CPU aus.
pub fn encode(before: &[String], q: u32, after: &[String]) -> Result<()> {
    let go = |enc: &str| {
        let mut a = before.to_vec();
        a.extend(quality(enc, q));
        a.extend_from_slice(after);
        run(&a)
    };
    let enc = encoder();
    match go(enc) {
        Err(_) if enc != "libx264" => go("libx264").map(|_| ()),
        r => r.map(|_| ()),
    }
}

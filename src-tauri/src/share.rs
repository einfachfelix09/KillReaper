//! Hochladen zu clip.zenocity.cc: Anmeldung über den Browser, Upload in Stücken, Link zurück.
use crate::library::{Meta, Share};
use crate::{config, ff, win};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const CHUNK: usize = 16 * 1024 * 1024;

fn token_file() -> PathBuf {
    config::dir().join("anmeldung.bin")
}

/// Token und Name, aber nur für den Server, der die Anmeldung ausgestellt hat.
fn token_for(j: &Value, server: &str) -> Option<(String, String)> {
    if j["server"].as_str()? != base(server).ok()? {
        return None;
    }
    Some((j["token"].as_str()?.into(), j["name"].as_str().unwrap_or("").into()))
}

pub fn token(server: &str) -> Option<(String, String)> {
    let raw = win::unprotect(&std::fs::read(token_file()).ok()?).ok()?;
    token_for(&serde_json::from_slice(&raw).ok()?, server)
}

pub fn logout() {
    let _ = std::fs::remove_file(token_file());
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(300)))
        .user_agent(concat!("KillReaper/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// Nur https, unverschlüsselt höchstens zum eigenen PC (Tests). Keine Zugangsdaten in der Adresse.
pub fn safe_url(s: &str) -> Option<url::Url> {
    let u = url::Url::parse(s).ok()?;
    let local = matches!(u.host_str(), Some("localhost" | "127.0.0.1"));
    let plain = u.username().is_empty() && u.password().is_none();
    (plain && u.host_str().is_some() && (u.scheme() == "https" || (u.scheme() == "http" && local))).then_some(u)
}

/// Herkunft des Servers (Schema, Name, Port) – daran hängt auch die Anmeldung.
fn base(server: &str) -> Result<String> {
    let u = safe_url(server).ok_or_else(|| anyhow!("Die Server-Adresse muss mit https:// beginnen"))?;
    Ok(u.origin().ascii_serialization())
}

fn read(res: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<(u16, Value)> {
    let mut r = res.map_err(|e| anyhow!("Server nicht erreichbar ({e})"))?;
    let code = r.status().as_u16();
    let text = r.body_mut().read_to_string().unwrap_or_default();
    Ok((code, serde_json::from_str(&text).unwrap_or(Value::Null)))
}

fn ok((code, j): (u16, Value)) -> Result<Value> {
    match code {
        200..=299 if !j.is_null() => Ok(j),
        401 => {
            logout();
            bail!("Bitte neu mit Discord anmelden")
        }
        404 if j.is_null() => bail!("Teilen ist auf dem Server noch nicht freigeschaltet"),
        _ => bail!("{}", j["error"].as_str().map(String::from).unwrap_or(format!("Server-Fehler {code}"))),
    }
}

/// Startet die Anmeldung: Browser-Seite öffnen und warten, bis dort bestätigt wurde.
pub fn login(server: &str, open: impl Fn(&str), show: impl Fn(&str)) -> Result<String> {
    let (base, ag) = (base(server)?, agent());
    let j = ok(read(ag.post(format!("{base}/api/app/code")).send_json(json!({})))?)?;
    let (device, code) = (j["device"].as_str().context("Antwort unvollständig")?.to_string(), j["code"].as_str().context("Antwort unvollständig")?.to_string());
    show(&code);
    open(&format!("{base}/app/verbinden?code={code}"));
    let until = Instant::now() + Duration::from_secs(600);
    while Instant::now() < until {
        std::thread::sleep(Duration::from_secs(2));
        let (c, j) = read(ag.post(format!("{base}/api/app/token")).send_json(json!({ "device": device })))?;
        if c == 202 {
            continue;
        }
        let j = ok((c, j))?;
        let name = j["name"].as_str().unwrap_or("").to_string();
        let data = json!({ "token": j["token"].as_str().context("Antwort unvollständig")?, "name": name, "server": base });
        config::write_atomic(&token_file(), &win::protect(data.to_string().as_bytes())?)?;
        return Ok(name);
    }
    bail!("Die Anmeldung wurde nicht bestätigt")
}

/// Kleinere Fassung, die Discord direkt im Chat abspielt.
fn small(path: &Path, meta: &Meta) -> Result<PathBuf> {
    let dir = config::cache().join("teilen");
    std::fs::create_dir_all(&dir)?;
    let dst = dir.join(format!("{}.mp4", chrono::Local::now().format("%Y%m%d%H%M%S%3f")));
    let size = if meta.height > meta.width { "scale='min(1080,iw)':-2" } else { "scale=-2:'min(1080,ih)'" };
    let before = ["-i".into(), path.to_string_lossy().into(), "-vf".into(), size.into()];
    let mut after: Vec<String> = ["-maxrate", "9M", "-bufsize", "14M", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "160k", "-movflags", "+faststart"].map(String::from).to_vec();
    after.push(dst.to_string_lossy().into());
    ff::encode(&before, 25, &after)?;
    Ok(dst)
}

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

pub fn upload(server: &str, path: &Path, meta: &Meta, shrink: bool, title: &str, progress: impl Fn(f64, &str)) -> Result<Share> {
    let base = base(server)?;
    let (token, _) = token(server).ok_or_else(|| anyhow!("Bitte zuerst mit Discord anmelden"))?;
    let video = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    let mut temp = None;
    // Bis ~10 Mbit/s spielt Discord flüssig ab, alles darüber wird vorher verkleinert.
    if video && shrink && path.metadata()?.len() as f64 * 8.0 / meta.duration.max(0.1) > 10.5e6 {
        progress(0.0, "Wird für Discord vorbereitet");
        temp = Some(small(path, meta)?);
    }
    let file = temp.as_deref().unwrap_or(path);
    let res = (|| {
        let ag = agent();
        let auth = format!("Bearer {token}");
        let size = file.metadata()?.len();
        let body = json!({ "name": path.file_name().unwrap().to_string_lossy(), "title": title, "size": size, "kills": meta.kills });
        let j = ok(read(ag.post(format!("{base}/api/app/clips")).header("Authorization", &auth).send_json(body))?)?;
        let id = j["id"].as_str().context("Antwort unvollständig")?.to_string();
        let mut f = std::fs::File::open(file)?;
        let mut buf = vec![0u8; CHUNK];
        let (mut sent, mut tries) = (0u64, 0);
        while sent < size {
            progress(sent as f64 / size as f64, "Wird hochgeladen");
            f.seek(SeekFrom::Start(sent))?;
            let n = CHUNK.min((size - sent) as usize);
            f.read_exact(&mut buf[..n])?;
            let r = read(ag.put(format!("{base}/api/app/clips/{id}/stueck?offset={sent}")).header("Authorization", &auth).header("Content-Type", "application/octet-stream").send(&buf[..n]));
            match r {
                Ok((200, j)) => {
                    sent = j["received"].as_u64().context("Antwort unvollständig")?;
                    tries = 0;
                }
                // Der Server kennt den echten Stand – dort weitermachen
                Ok((409, j)) if j["received"].is_u64() && tries < 5 => {
                    sent = j["received"].as_u64().unwrap();
                    tries += 1;
                }
                Ok((c, _)) if c >= 500 && tries < 5 => tries += 1,
                Err(_) if tries < 5 => tries += 1,
                Ok(x) => {
                    ok(x)?;
                    bail!("Unerwartete Antwort vom Server")
                }
                Err(e) => return Err(e),
            }
            if tries > 0 {
                std::thread::sleep(Duration::from_secs(1 << tries.min(4)));
            }
        }
        progress(1.0, "Wird fertig gestellt");
        let j = ok(read(ag.post(format!("{base}/api/app/clips/{id}/fertig")).header("Authorization", &auth).send_json(json!({})))?)?;
        Ok(Share { id, url: j["url"].as_str().context("Antwort unvollständig")?.into() })
    })();
    if let Some(t) = temp {
        let _ = std::fs::remove_file(t);
    }
    res
}

pub fn remove(server: &str, id: &str) -> Result<()> {
    let (token, _) = token(server).ok_or_else(|| anyhow!("Bitte zuerst mit Discord anmelden"))?;
    let r = read(agent().delete(format!("{}/api/app/clips/{id}", base(server)?)).header("Authorization", format!("Bearer {token}")).call())?;
    if r.0 == 404 && !r.1.is_null() {
        return Ok(());
    }
    ok(r).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_sichere_adressen() {
        for bad in ["http://clip.zenocity.cc", "http://localhost:x@boese.de", "http://localhost:1@boese.de/", "http://127.0.0.1:80@boese.de", "http://127.0.0.1.boese.de", "https://a@clip.zenocity.cc", "https://a:b@clip.zenocity.cc", "file:///c:/x", "javascript:alert(1)", "https://", ""] {
            assert!(safe_url(bad).is_none(), "{bad}");
        }
        assert_eq!(base("https://CLIP.zenocity.cc/").unwrap(), "https://clip.zenocity.cc");
        assert_eq!(base("http://127.0.0.1:4355").unwrap(), "http://127.0.0.1:4355");
    }

    #[test]
    fn anmeldung_gilt_nur_fuer_ihren_server() {
        let j = json!({ "token": "t", "name": "n", "server": "https://clip.zenocity.cc" });
        assert!(token_for(&j, "https://clip.zenocity.cc/").is_some());
        assert!(token_for(&j, "https://boese.de").is_none());
        assert!(token_for(&json!({ "token": "t", "name": "n" }), "https://clip.zenocity.cc").is_none());
    }
}

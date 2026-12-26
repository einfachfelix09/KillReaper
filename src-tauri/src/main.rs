#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod audio;
mod beats;
mod config;
mod detect;
mod ff;
mod library;
mod montage;
mod recorder;
mod share;
mod win;

use config::Config;
use library::{Item, Library, Meta, Share};
use recorder::{Note, Recorder};
use serde::Serialize;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

struct App {
    cfg: Arc<Mutex<Config>>,
    lib: Library,
    rec: Arc<Recorder>,
    cancel: AtomicBool,
    montage: AtomicBool,
    stop_twins: AtomicBool,
    keys: Mutex<Vec<String>>,
    /// Offen seit wann, und welches Fenster vorher vorn war
    overlay: Mutex<Option<(isize, Instant)>>,
}

type Res<T> = Result<T, String>;

fn text<T>(r: anyhow::Result<T>) -> Res<T> {
    r.map_err(|e| e.to_string())
}

impl App {
    fn cfg(&self) -> Config {
        self.cfg.lock().unwrap().clone()
    }
    fn file(&self, p: &str) -> Res<PathBuf> {
        text(self.lib.check(&self.cfg(), p))
    }
}

#[derive(Serialize)]
struct Overview {
    config: Config,
    status: recorder::Status,
    monitors: Vec<win::Monitor>,
    user: Option<String>,
    keys_failed: Vec<String>,
    encoder: &'static str,
    version: &'static str,
}

#[tauri::command(async)]
fn overview(app: State<App>) -> Overview {
    Overview {
        config: app.cfg(),
        status: app.rec.status(),
        monitors: win::monitors(),
        user: share::token(&app.cfg().server).map(|t| t.1),
        keys_failed: app.keys.lock().unwrap().clone(),
        encoder: ff::encoder(),
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[tauri::command]
fn status(app: State<App>) -> recorder::Status {
    app.rec.status()
}

#[tauri::command(async)]
fn set_config(h: AppHandle, app: State<App>, mut config: Config) -> Res<Vec<String>> {
    config.clamp();
    // Der Server ist keine Einstellung der Oberfläche
    config.server = app.cfg().server;
    text(std::fs::create_dir_all(&config.output).map_err(Into::into))?;
    text(config.save())?;
    let old = std::mem::replace(&mut *app.cfg.lock().unwrap(), config.clone());
    for d in config.roots() {
        let _ = h.asset_protocol_scope().allow_directory(d, true);
    }
    if !config.same_capture(&old) {
        app.rec.reload();
    }
    bind_keys(&h);
    badge(&h);
    preview(&h, &old, &config);
    let _ = h.emit("config", ());
    Ok(app.keys.lock().unwrap().clone())
}

#[tauri::command(async)]
fn list(app: State<App>) -> Vec<Item> {
    app.lib.list(&app.cfg())
}

#[tauri::command(async)]
fn thumb(app: State<App>, path: String) -> Res<String> {
    let p = app.file(&path)?;
    text(app.lib.thumb(&p)).map(|p| p.to_string_lossy().into())
}

#[tauri::command(async)]
fn details(app: State<App>, path: String) -> Res<Meta> {
    let p = app.file(&path)?;
    text(app.lib.details(&p))
}

#[tauri::command(async)]
fn find_kills(app: State<App>, path: String) -> Res<Meta> {
    let p = app.file(&path)?;
    text(app.lib.scan(&p, &app.cfg()))
}

#[tauri::command(async)]
fn set_kills(app: State<App>, path: String, mut kills: Vec<f64>) -> Res<()> {
    let p = app.file(&path)?;
    kills.retain(|k| k.is_finite() && *k >= 0.0);
    kills.sort_by(f64::total_cmp);
    text(app.lib.update(&p, |m| (m.kills, m.scanned) = (kills, true)))
}

#[tauri::command(async)]
fn trim(app: State<App>, path: String, from: f64, to: f64) -> Res<String> {
    let p = app.file(&path)?;
    text(app.lib.trim(&p, from, to)).map(|p| p.to_string_lossy().into())
}

#[tauri::command(async)]
fn delete(app: State<App>, path: String) -> Res<()> {
    let p = app.file(&path)?;
    text(app.lib.delete(&[p]))
}

#[tauri::command(async)]
fn delete_many(app: State<App>, paths: Vec<String>) -> Res<()> {
    let l = paths.iter().map(|p| app.file(p)).collect::<Res<Vec<_>>>()?;
    text(app.lib.delete(&l))
}

#[tauri::command(async)]
fn find_twins(h: AppHandle, app: State<App>) -> Res<Vec<library::Twins>> {
    app.stop_twins.store(false, Ordering::SeqCst);
    text(app.lib.twins(&app.cfg(), &|v| {
        let _ = h.emit("twins", v);
        !app.stop_twins.load(Ordering::SeqCst)
    }))
}

#[tauri::command]
fn stop_twins(app: State<App>) {
    app.stop_twins.store(true, Ordering::SeqCst);
}

#[tauri::command(async)]
fn reveal(app: State<App>, path: Option<String>) -> Res<()> {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new("explorer.exe");
    match path {
        Some(p) => c.raw_arg(format!("/select,\"{}\"", app.file(&p)?.display())),
        None => c.arg(&app.cfg().output),
    };
    c.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn copy_text(text: String) -> Res<()> {
    arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn copy_image(app: State<App>, path: String) -> Res<()> {
    let img = image::open(app.file(&path)?).map_err(|e| e.to_string())?.to_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    arboard::Clipboard::new().and_then(|mut c| c.set_image(arboard::ImageData { width: w, height: h, bytes: img.into_raw().into() })).map_err(|e| e.to_string())
}

/// Datei in die Zwischenablage: in Discord Strg+V, ganz ohne Server.
#[tauri::command(async)]
fn copy_file(app: State<App>, path: String) -> Res<()> {
    let p = app.file(&path)?;
    let meta = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) { text(app.lib.details(&p))? } else { app.lib.meta(&p) };
    let f = if meta.duration > 0.0 { text(share::fit(&p, &meta, app.cfg().discord_mb))? } else { p };
    arboard::Clipboard::new().and_then(|mut c| c.set().file_list(&[f])).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn clip_now(app: State<App>) -> Res<()> {
    text(app.rec.clip_now())
}

#[tauri::command(async)]
fn toggle_record(app: State<App>) -> Res<bool> {
    text(app.rec.toggle_record())
}

#[tauri::command(async)]
fn screenshot(h: AppHandle) {
    shoot(&h);
}

#[tauri::command(async)]
fn login(h: AppHandle, app: State<App>) -> Res<String> {
    let show = |c: &str| {
        let _ = h.emit("login-code", c);
    };
    text(share::login(&app.cfg().server, open_url, show))
}

#[tauri::command(async)]
fn logout() {
    share::logout();
}

fn open_url(url: &str) {
    if let Some(url) = share::safe_url(url) {
        let _ = std::process::Command::new("rundll32.exe").args(["url.dll,FileProtocolHandler", url.as_str()]).spawn();
    }
}

#[tauri::command(async)]
fn upload(h: AppHandle, app: State<App>, path: String, title: String) -> Res<Share> {
    let p = app.file(&path)?;
    let cfg = app.cfg();
    let meta = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4")) { text(app.lib.details(&p))? } else { app.lib.meta(&p) };
    if let Some(s) = meta.share {
        return Ok(s);
    }
    let s = text(share::upload(&cfg.server, &p, &meta, cfg.share_small, &title, |v, t| {
        let _ = h.emit("upload", json!({ "path": path, "value": v, "text": t }));
    }))?;
    text(app.lib.update(&p, |m| m.share = Some(s.clone())))?;
    Ok(s)
}

#[tauri::command(async)]
fn unshare(app: State<App>, path: String) -> Res<()> {
    let p = app.file(&path)?;
    if let Some(s) = app.lib.meta(&p).share {
        text(share::remove(&app.cfg().server, &s.id))?;
    }
    text(app.lib.update(&p, |m| m.share = None))
}

#[tauri::command(async)]
fn music(app: State<App>) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(app.cfg().music_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| ["mp3", "wav", "m4a", "ogg", "flac"].contains(&e.to_string_lossy().to_lowercase().as_str())))
        .map(|p| p.to_string_lossy().into())
        .collect();
    v.sort();
    v
}

#[tauri::command(async)]
fn make_montage(h: AppHandle, app: State<App>, job: montage::Job) -> Res<String> {
    if app.montage.swap(true, Ordering::SeqCst) {
        return Err("Es läuft schon eine Montage".into());
    }
    app.cancel.store(false, Ordering::SeqCst);
    let step = |v: f64, t: &str| {
        let _ = h.emit("montage", json!({ "value": v, "text": t }));
    };
    let r = (|| {
        let cfg = app.cfg();
        let mut src = vec![];
        for c in &job.clips {
            let p = app.lib.check(&cfg, &c.to_string_lossy())?;
            let mut m = app.lib.details(&p)?;
            if m.kills.is_empty() && !m.scanned {
                step(0.01, "Kills werden gesucht");
                m = app.lib.scan(&p, &cfg)?;
            }
            src.push(montage::Source { path: p, kills: m.kills, audio: m.audio });
        }
        let done = montage::render(&job, &src, &cfg.output.join("Montagen"), &step, &|| app.cancel.load(Ordering::SeqCst))?;
        app.lib.update(&done.path, |m| (m.kills, m.scanned) = (done.kills, true))?;
        app.lib.details(&done.path)?;
        Ok(done.path)
    })();
    app.montage.store(false, Ordering::SeqCst);
    let _ = h.emit("library", ());
    text(r).map(|p| p.to_string_lossy().into())
}

#[tauri::command]
fn cancel_montage(app: State<App>) {
    app.cancel.store(true, Ordering::SeqCst);
}

// --- Ereignisse, Tasten, Fenster -------------------------------------------------------------

/// Der aufgenommene Bildschirm samt Skalierung; dort läuft das Spiel.
fn target(h: &AppHandle) -> Option<(win::Monitor, f64)> {
    let want = h.state::<App>().cfg().monitor;
    let all = win::monitors();
    let m = all.iter().find(|m| m.index == want).or(all.first())?.clone();
    let scale = h.available_monitors().ok()?.iter().find(|t| (t.position().x, t.position().y) == (m.x, m.y)).map_or(1.0, |t| t.scale_factor());
    Some((m, scale))
}

/// Fenster an einen Platz im 3×3-Raster setzen, `shift` rückt es vom Rand weg.
fn place(h: &AppHandle, w: &tauri::WebviewWindow, pos: u32, size: (f64, f64), shift: f64) {
    let Some((m, s)) = target(h) else { return };
    let at = |cell: u32, full: u32, part: f64, extra: f64| {
        let room = full as f64 - part * s;
        let edge = (16.0 + extra) * s;
        match cell {
            0 => edge,
            1 => room / 2.0 + if extra > 0.0 { extra * s } else { 0.0 },
            _ => room - edge,
        }
    };
    let (x, y) = (at(pos % 3, m.width, size.0, 0.0), at(pos / 3, m.height, size.1, shift));
    let _ = w.set_position(PhysicalPosition::new(m.x + x as i32, m.y + y as i32));
}

fn open_overlay(h: &AppHandle) {
    let (Some(w), Some((m, _))) = (h.get_webview_window("overlay"), target(h)) else { return };
    let app = h.state::<App>();
    let mut before = app.overlay.lock().unwrap();
    if before.is_some() {
        return;
    }
    *before = Some((win::front_window(), Instant::now()));
    drop(before);
    let _ = w.set_position(PhysicalPosition::new(m.x, m.y));
    let _ = w.set_size(PhysicalSize::new(m.width, m.height));
    // Entwurfsgröße 1080p, auf anderen Bildschirmen mitwachsen
    let _ = w.set_zoom((m.height as f64 / 1080.0).max(0.6) / w.scale_factor().unwrap_or(1.0));
    let _ = w.show();
    let _ = w.set_focus();
    let _ = h.emit("overlay", true);
}

/// `back`: das Spiel wieder nach vorn holen (nicht beim Wechsel in ein anderes Fenster).
fn hide_overlay(h: &AppHandle, back: bool) {
    let Some((hwnd, _)) = h.state::<App>().overlay.lock().unwrap().take() else { return };
    let _ = h.emit("overlay", false);
    if let Some(w) = h.get_webview_window("overlay") {
        if back {
            win::to_front(hwnd);
        }
        let _ = w.hide();
    }
}

#[tauri::command(async)]
fn close_overlay(h: AppHandle) {
    hide_overlay(&h, true);
}

#[tauri::command(async)]
fn open_app(h: AppHandle) {
    hide_overlay(&h, false);
    show_main(&h);
}

/// Roter Punkt oben links während einer Aufnahme.
fn badge(h: &AppHandle) {
    let (Some(w), Some(app)) = (h.get_webview_window("badge"), h.try_state::<App>()) else { return };
    let rec = app.rec.status().recording.filter(|_| app.cfg().badge);
    let _ = h.emit("badge", rec);
    if rec.is_none() {
        let _ = w.hide();
    } else {
        place(h, &w, app.cfg().badge_pos, BADGE, 0.0);
        let _ = w.show();
    }
}

const BADGE: (f64, f64) = (136.0, 39.0);

/// Nach dem Umstellen kurz zeigen, wo die Einblendung jetzt sitzt.
fn preview(h: &AppHandle, old: &Config, new: &Config) {
    if new.toast && (old.toast_pos, old.toast) != (new.toast_pos, new.toast) {
        toast(h, "ok", "Meldungen erscheinen hier");
    }
    if new.badge && (old.badge_pos, old.badge) != (new.badge_pos, new.badge) && h.state::<App>().rec.status().recording.is_none() {
        let Some(w) = h.get_webview_window("badge") else { return };
        let _ = h.emit("badge", 0);
        place(h, &w, new.badge_pos, BADGE, 0.0);
        let _ = w.show();
        let h = h.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(2500));
            badge(&h);
        });
    }
}

/// Kleine Einblendung oben rechts; für Aufnahmen unsichtbar, nimmt nie den Fokus.
fn toast(h: &AppHandle, kind: &str, msg: &str) {
    let _ = h.emit("toast", json!({ "kind": kind, "text": msg }));
    let (Some(w), Some(app)) = (h.get_webview_window("toast"), h.try_state::<App>()) else { return };
    let cfg = app.cfg();
    // Fehler kommen immer, sonst merkt man nicht, dass nichts gespeichert wurde
    if !cfg.toast && kind != "err" {
        return;
    }
    let shift = if cfg.badge && cfg.badge_pos == cfg.toast_pos { 40.0 } else { 0.0 };
    place(h, &w, cfg.toast_pos, (320.0, 64.0), shift);
    let _ = w.show();
    static LAST: Mutex<u64> = Mutex::new(0);
    let id = {
        let mut l = LAST.lock().unwrap();
        *l += 1;
        *l
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(2600));
        if *LAST.lock().unwrap() == id {
            let _ = w.hide();
        }
    });
}

fn shoot(h: &AppHandle) {
    match recorder::screenshot(&h.state::<App>().cfg()) {
        Ok(_) => {
            toast(h, "ok", "Bild gespeichert");
            let _ = h.emit("library", ());
        }
        Err(e) => toast(h, "err", &format!("Bild fehlgeschlagen: {e}")),
    }
}

fn on_note(h: &AppHandle, n: Note) {
    match n {
        Note::Status => {
            let _ = h.emit("status", ());
            let h = h.clone();
            std::thread::spawn(move || badge(&h));
        }
        Note::Kill => {
            let _ = h.emit("status", ());
            toast(h, "kill", "Kill erkannt");
        }
        Note::Error(e) => toast(h, "err", &e),
        Note::Saved(s) => {
            if let Some(app) = h.try_state::<App>() {
                let _ = app.lib.update(&s.path, |m| (m.kills, m.deaths, m.scanned) = (s.kills.clone(), s.deaths.clone(), true));
            }
            let what = match s.kills.len() {
                0 => "Clip gespeichert".into(),
                1 => "Clip gespeichert · 1 Kill".to_string(),
                n => format!("Clip gespeichert · {n} Kills"),
            };
            toast(h, "ok", &what);
            let _ = h.emit("library", ());
        }
    }
}

fn bind_keys(h: &AppHandle) {
    let app = h.state::<App>();
    let cfg = app.cfg();
    let gs = h.global_shortcut();
    let _ = gs.unregister_all();
    let mut failed = vec![];
    for (key, act) in [(cfg.key_clip, 0), (cfg.key_record, 1), (cfg.key_shot, 2), (cfg.key_overlay, 3)] {
        if key.trim().is_empty() {
            continue;
        }
        let r = gs.on_shortcut(key.as_str(), move |h, _, e| {
            if e.state != ShortcutState::Pressed {
                return;
            }
            let h = h.clone();
            std::thread::spawn(move || {
                let app = h.state::<App>();
                let r = match act {
                    0 => app.rec.clip_now(),
                    1 => app.rec.toggle_record().map(|on| toast(&h, "rec", if on { "Aufnahme läuft" } else { "Aufnahme beendet" })),
                    2 => {
                        shoot(&h);
                        Ok(())
                    }
                    _ => {
                        if app.overlay.lock().unwrap().is_some() {
                            hide_overlay(&h, true);
                        } else {
                            open_overlay(&h);
                        }
                        Ok(())
                    }
                };
                if let Err(e) = r {
                    toast(&h, "err", &e.to_string());
                }
            });
        });
        if r.is_err() {
            failed.push(key);
        }
    }
    *app.keys.lock().unwrap() = failed;
}

fn show_main(h: &AppHandle) {
    if let Some(w) = h.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn setup(h: &AppHandle) -> anyhow::Result<()> {
    let cfg = Config::load();
    std::fs::create_dir_all(&cfg.output)?;
    let scope = h.asset_protocol_scope();
    for d in cfg.roots() {
        scope.allow_directory(d, true)?;
    }
    std::fs::create_dir_all(config::cache().join("vorschau"))?;
    scope.allow_directory(config::cache().join("vorschau"), false)?;

    let cfg = Arc::new(Mutex::new(cfg));
    let nh = h.clone();
    let rec = Recorder::start(cfg.clone(), Arc::new(move |n| on_note(&nh, n)));
    h.manage(App { cfg, lib: Library::load(), rec, cancel: AtomicBool::new(false), montage: AtomicBool::new(false), stop_twins: AtomicBool::new(false), keys: Mutex::default(), overlay: Mutex::default() });

    let hidden = std::env::args().any(|a| a == "--tray");
    WebviewWindowBuilder::new(h, "main", WebviewUrl::App("index.html".into()))
        .title("KillReaper")
        .inner_size(1440.0, 880.0)
        .min_inner_size(960.0, 620.0)
        .theme(Some(tauri::Theme::Dark))
        .visible(!hidden)
        .build()?;
    // Alle Einblendungen sind für Aufnahmen unsichtbar
    let float = |label: &str, page: &str, w: f64, hh: f64, focus: bool| {
        WebviewWindowBuilder::new(h, label, WebviewUrl::App(page.into()))
            .title("KillReaper")
            .inner_size(w, hh)
            .decorations(false)
            .transparent(true)
            .shadow(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .resizable(false)
            .focused(false)
            .focusable(focus)
            .content_protected(true)
            .visible(false)
            .build()
    };
    float("toast", "toast.html", 320.0, 64.0, false)?.set_ignore_cursor_events(true)?;
    float("badge", "badge.html", BADGE.0, BADGE.1, false)?.set_ignore_cursor_events(true)?;
    float("overlay", "overlay.html", 1280.0, 720.0, true)?;

    let menu = Menu::with_items(h, &[&MenuItem::with_id(h, "open", "Öffnen", true, None::<&str>)?, &MenuItem::with_id(h, "quit", "Beenden", true, None::<&str>)?])?;
    TrayIconBuilder::new()
        .icon(h.default_window_icon().unwrap().clone())
        .tooltip("KillReaper")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|h, e| match e.id().as_ref() {
            "open" => show_main(h),
            _ => {
                let h = h.clone();
                std::thread::spawn(move || {
                    h.state::<App>().rec.shutdown();
                    h.exit(0);
                });
            }
        })
        .on_tray_icon_event(|t, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, .. } = e {
                show_main(t.app_handle());
            }
        })
        .build(h)?;
    bind_keys(h);
    Ok(())
}

/// Kommandozeile für Tests ohne Oberfläche.
fn cli(args: &[String]) -> Option<anyhow::Result<()>> {
    let cfg = Config::load();
    match args.first().map(String::as_str) {
        Some("--kills") => Some((|| {
            for f in &args[1..] {
                let name = Path::new(f).file_name().unwrap().to_string_lossy();
                match detect::scan(Path::new(f), &cfg) {
                    Ok((k, d)) => println!("{name}\t{k:?}\tTode {d:?}"),
                    Err(e) => println!("{name}\t{e}"),
                }
            }
            Ok(())
        })()),
        Some("--montage") => Some((|| {
            let job: montage::Job = serde_json::from_slice(&std::fs::read(&args[1])?)?;
            let mut src = vec![];
            for c in &job.clips {
                let i = ff::probe(c)?;
                src.push(montage::Source { path: c.clone(), kills: detect::scan(c, &cfg)?.0, audio: i.audio });
            }
            let d = montage::render(&job, &src, Path::new(&args[2]), &|v, t| println!("{:3.0}% {t}", v * 100.0), &|| false)?;
            println!("{} {:?}", d.path.display(), d.kills);
            Ok(())
        })()),
        _ => None,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(r) = cli(&args) {
        if let Err(e) = r {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|h, _, _| show_main(h)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            overview, status, set_config, list, thumb, details, find_kills, set_kills, trim, delete, delete_many, reveal, copy_text, copy_image, clip_now, toggle_record, screenshot, login, logout, upload,
            unshare, music, make_montage, cancel_montage, close_overlay, open_app, copy_file, find_twins, stop_twins
        ])
        .on_window_event(|w, e| {
            // Schließen = in die Taskleiste, der Puffer läuft weiter
            match e {
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    if w.label() == "overlay" {
                        hide_overlay(w.app_handle(), true);
                    } else {
                        let _ = w.hide();
                    }
                }
                WindowEvent::Focused(false) if w.label() == "overlay" => {
                    let old = w.state::<App>().overlay.lock().unwrap().is_some_and(|o| o.1.elapsed() > Duration::from_millis(500));
                    if old {
                        hide_overlay(w.app_handle(), false);
                    }
                }
                _ => {}
            }
        })
        .setup(|a| setup(a.handle()).map_err(|e| e.into()))
        .run(tauri::generate_context!())
        .expect("KillReaper konnte nicht starten");
}

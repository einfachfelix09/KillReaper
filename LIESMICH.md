# Zeno Clips

Aufnahme-App für ZenoCity (Rust, Tauri 2, FFmpeg). Nimmt immer den ganzen Bildschirm auf und liest nur das Bild. Sie greift nicht ins Spiel ein.

| Taste | Wirkung |
|---|---|
| Alt+F5 | Overlay im Spiel |
| Alt+F6 | Bild |
| Alt+F7 | Clip der letzten Minute |
| Alt+F8 | Aufnahme starten und beenden |

## Bauen
`cargo build --release` in `src-tauri` (Ziel: `C:/ZenoBau/zeno-clips-target`). Neben die exe gehört `bin/` mit `ffmpeg.exe` und `ffprobe.exe` (ab Version 8, mit `ddagrab` und `gfxcapture`).
Signieren: `signieren.ps1 -Datei <exe>` (selbst ausgestelltes Zertifikat „ZenoCity“, Windows warnt damit auf fremden PCs weiter).

## Testen
- `cargo test --release` prüft Erkennung, Takt und Schnitte.
- `cargo test --release -- --ignored aufnahme` nimmt kurz den echten Bildschirm auf (1080p und 1440p).
- `zeno-clips.exe --kills <dateien>` und `--montage <job.json> <ordner>` laufen ohne Fenster.
- `ZENO_CLIPS_DATEN=<ordner>` trennt Einstellungen und Zwischenspeicher vom echten Profil.

## Teilen
- **Für Discord kopieren:** legt die Datei passend verkleinert in die Zwischenablage, ohne Server.
- **Link:** lädt zu `clip.zenocity.cc` hoch (Repo `zenocity-clip`, Zweig `zeno-clips-app`).

<img src="ui/logo.png" width="180" alt="">

# KillReaper

Windows-App, die FiveM-Kills von selbst als Clip speichert. Sie nimmt dauernd im Hintergrund auf, erkennt Kills im Bild und legt die Sekunden davor und danach ab. Gebaut für ZenoCity, geschrieben in Rust mit Tauri.

KillReaper ist der Nachfolger von KillClip. Die alte Python-Version liegt im Zweig [`python`](../../tree/python).

## Was die App kann

- Kills automatisch clippen, mit Marke an der richtigen Stelle. Erkannt werden das rote X von GTA und die Meldung „Du hast … getötet“. Der eigene Killdot darf jede Form und Größe haben.
- Die letzten Sekunden oder Minuten auf Taste sichern, dazu lange Aufnahmen und Bilder.
- Immer der ganze Bildschirm, 720p, 1080p oder 1440p, 30 oder 60 Bilder pro Sekunde, über die Grafikkarte.
- Overlay im Spiel mit einstellbarem Platz. Einblendungen siehst nur du, in Clips fehlen sie.
- Bibliothek mit Ordnerbaum (einklappen, ganze Ordner löschen), Suche, Vorschau und Schnitt.
- Montagen im Takt der Musik, 16:9 oder 9:16.
- Für Discord kopieren: verkleinert den Clip auf die Dateigrenze und legt ihn in die Zwischenablage.
- Aufräumen: alte Clips löschen, vorher auf Kills prüfen, Duplikate finden.

Links zum Teilen brauchen einen passenden Server. Der ist noch nicht online.

| Taste | |
|---|---|
| Alt+F5 | Overlay |
| Alt+F6 | Bild |
| Alt+F7 | Clip sichern |
| Alt+F8 | Aufnahme starten und beenden |

Alle Tasten lassen sich ändern.

## Fair Play

KillReaper ist ein reines Aufnahme-Werkzeug. Es liest nur das Bildschirmbild, wie OBS oder NVIDIA ShadowPlay. Es greift nicht in GTA, FiveM oder deren Speicher ein und schickt keine Eingaben ins Spiel.

## Bauen

Nötig sind Windows 10 oder 11 (64 Bit), Rust und FFmpeg ab Version 8.

```
cd src-tauri
cargo build --release
```

Neben die fertige `killreaper.exe` gehört ein Ordner `bin` mit `ffmpeg.exe` und `ffprobe.exe`. Die Kill-Meldung wird mit der Windows-Texterkennung auf Deutsch gelesen.

- `cargo test --release` prüft Erkennung, Takt, Schnitte und Bibliothek.
- `cargo test --release -- --ignored aufnahme` nimmt kurz den echten Bildschirm auf.
- `killreaper.exe --kills <dateien>` sucht Kills ohne Fenster, `--montage <job.json> <ordner>` rendert eine Montage.
- `KILLREAPER_DATEN=<ordner>` trennt Einstellungen und Zwischenspeicher vom echten Profil.
- `tools/logo.py` rendert das Logo mit Blender, `tools/icon.py` baut daraus die Icons.
- `signieren.ps1 -Datei <exe>` signiert mit einem selbst ausgestellten Zertifikat. Windows warnt damit auf fremden PCs trotzdem.

## Lizenz

MIT, siehe [LICENSE](LICENSE). Schriften Chakra Petch und Barlow: SIL Open Font License. Symbole: Font Awesome Free. FFmpeg ist nicht enthalten.

GTA V, FiveM, Discord und NVIDIA sind Marken ihrer Inhaber. Das Projekt gehört zu keinem davon.

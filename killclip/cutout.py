"""Eigenes Thumbnail-Intro: Charakter freistellen (KI lokal über OpenCV-DNN), Logo vorbereiten, Glow-Farbe.

Ablage im Ordner „Intro“ des Ausgabeordners: charakter.png, logo.png, intro.json ({"color": "#rrggbb"}).
Das Freistell-Modell (IS-Net, 178 MB) wird beim ersten Mal nach %LOCALAPPDATA%/KillClip/models geladen.
"""
import colorsys
import hashlib
import json
import os
import threading
import urllib.request
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

from .config import ROOT

MODEL_NAME = "isnet-general-use.onnx"
MODEL_URL = "https://github.com/danielgatis/rembg/releases/download/v0.0.0/isnet-general-use.onnx"
MODEL_SHA256 = "60920e99c45464f2ba57bee2ad08c919a52bbf852739e96947fbb4358c0d964a"
MODEL_MIN_BYTES = 150_000_000
SIZE = 1024
CHAR, LOGO, META = "charakter.png", "logo.png", "intro.json"

_net = None
_lock = threading.Lock()


def _model_candidates() -> list[Path]:
    local = Path(os.environ.get("LOCALAPPDATA", ROOT)) / "KillClip" / "models" / MODEL_NAME
    return [local, ROOT / "models" / MODEL_NAME, Path.home() / ".u2net" / MODEL_NAME]


def model_ready() -> bool:
    return any(p.is_file() and p.stat().st_size >= MODEL_MIN_BYTES for p in _model_candidates())


def ensure_model(progress=None) -> Path:
    for p in _model_candidates():
        if p.is_file() and p.stat().st_size >= MODEL_MIN_BYTES:
            return p
    dst = _model_candidates()[0]
    dst.parent.mkdir(parents=True, exist_ok=True)
    part = dst.with_suffix(".part")
    req = urllib.request.Request(MODEL_URL, headers={"User-Agent": "KillClip"})
    with urllib.request.urlopen(req, timeout=60) as resp, open(part, "wb") as fh:
        total = int(resp.headers.get("Content-Length") or 0)
        done = 0
        while chunk := resp.read(1 << 20):
            fh.write(chunk)
            done += len(chunk)
            if progress and total:
                progress(done / total)
    sha = hashlib.sha256()
    with open(part, "rb") as fh:
        while chunk := fh.read(1 << 20):
            sha.update(chunk)
    if sha.hexdigest() != MODEL_SHA256:
        part.unlink(missing_ok=True)
        raise RuntimeError("Freistell-Modell fehlerhaft geladen – nochmal versuchen")
    part.replace(dst)
    return dst


def _get_net(progress=None):
    global _net
    with _lock:
        if _net is None:
            _net = cv2.dnn.readNetFromONNX(str(ensure_model(progress)))
        return _net


def _has_cutout(im: Image.Image) -> bool:
    if im.mode not in ("RGBA", "LA", "PA") and "transparency" not in im.info:
        return False
    a = np.asarray(im.convert("RGBA").getchannel("A"))
    return (a < 250).mean() > 0.02


def _main_subject(alpha: np.ndarray) -> np.ndarray:
    n, lab, st, _ = cv2.connectedComponentsWithStats((alpha > 0).astype(np.uint8), 8)
    if n <= 1:
        return alpha
    areas = st[1:, cv2.CC_STAT_AREA]
    keep = [i + 1 for i, area in enumerate(areas) if area >= areas.max() * 0.06]
    return np.where(np.isin(lab, keep), alpha, 0).astype(np.uint8)


def _trim(im: Image.Image) -> Image.Image:
    box = im.getchannel("A").getbbox()
    if not box:
        raise RuntimeError("Nichts gefunden – anderes Bild wählen")
    return im.crop(box)


def cut_character(src: Path, dst: Path, progress=None) -> Path:
    """Charakter freistellen. Schon freigestellte PNGs werden nur zugeschnitten."""
    im = Image.open(src)
    if _has_cutout(im):
        out = im.convert("RGBA")
    else:
        rgb = np.asarray(im.convert("RGB"))
        net = _get_net(progress)
        blob = cv2.dnn.blobFromImage(rgb, 1 / 255.0, (SIZE, SIZE), (127.5, 127.5, 127.5), swapRB=False)
        with _lock:
            net.setInput(blob)
            pred = net.forward()[0, 0]
        pred = (pred - pred.min()) / max(1e-6, float(pred.max() - pred.min()))
        mask = cv2.resize(pred, (rgb.shape[1], rgb.shape[0]), interpolation=cv2.INTER_LINEAR)
        alpha = np.clip(mask * 255, 0, 255).astype(np.uint8)
        alpha[alpha < 24] = 0
        alpha = _main_subject(alpha)
        out = Image.fromarray(np.dstack([rgb, alpha]), "RGBA")
    out = _trim(out)
    out.thumbnail((2000, 2000), Image.LANCZOS)
    dst.parent.mkdir(parents=True, exist_ok=True)
    out.save(dst)
    return dst


def prepare_logo(src: Path, dst: Path) -> Path:
    """Logo übernehmen; ohne Transparenz wird ein einfarbiger Hintergrund (Farbe der Ränder) entfernt."""
    im = Image.open(src)
    if _has_cutout(im):
        out = im.convert("RGBA")
    else:
        rgb = np.asarray(im.convert("RGB")).astype(np.float32)
        border = np.concatenate([rgb[0], rgb[-1], rgb[:, 0], rgb[:, -1]])
        bg = np.median(border, axis=0)
        if np.abs(border - bg).max(axis=1).mean() > 40:
            out = im.convert("RGBA")
        else:
            dist = np.abs(rgb - bg).max(axis=2)
            alpha = np.clip((dist - 18) / 40, 0, 1) * 255
            out = Image.fromarray(np.dstack([rgb, alpha]).astype(np.uint8), "RGBA")
    out = _trim(out)
    out.thumbnail((1600, 1600), Image.LANCZOS)
    dst.parent.mkdir(parents=True, exist_ok=True)
    out.save(dst)
    return dst


def logo_color(path: Path, fallback: str = "#cd1628") -> str:
    """Kräftigste Farbe im Logo als Glow; graue Logos bekommen die Ersatzfarbe."""
    im = Image.open(path).convert("RGBA")
    im.thumbnail((200, 200))
    a = np.asarray(im).reshape(-1, 4).astype(np.float32) / 255
    px = a[a[:, 3] > 0.5][:, :3]
    if not len(px):
        return fallback
    hsv = np.array([colorsys.rgb_to_hsv(*p) for p in px])
    vivid = hsv[(hsv[:, 1] > 0.45) & (hsv[:, 2] > 0.35)]
    if len(vivid) < len(px) * 0.04:
        return fallback
    hue = np.angle(np.mean(np.exp(2j * np.pi * vivid[:, 0]))) / (2 * np.pi) % 1
    r, g, b = colorsys.hsv_to_rgb(hue, 0.88, 0.85)
    return "#{:02x}{:02x}{:02x}".format(int(r * 255), int(g * 255), int(b * 255))


def read_meta(folder: Path) -> dict:
    try:
        return json.loads((Path(folder) / META).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}


def write_meta(folder: Path, **data) -> dict:
    meta = {**read_meta(folder), **data}
    Path(folder).mkdir(parents=True, exist_ok=True)
    (Path(folder) / META).write_text(json.dumps(meta, indent=2), encoding="utf-8")
    return meta

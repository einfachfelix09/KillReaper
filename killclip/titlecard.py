"""Intro-Titelkarte: animierte Grafik (Logo + Titel + Untertitel) als transparentes Video zum Drüberlegen.

Stile:
  clean  ruhig, kein Flash/Wackeln/Glitch, ohne Untertitel:
         ThumbCard – eigenes Thumbnail: Ordner „Intro“ im Ausgabeordner mit charakter.png (freigestellt) + logo.png
         CleanCard – sonst: Logo + gezeichneter Titel, Buchstaben rücken zusammen, feine Linie
  slam   TitleCard – laut, für das Teaser-Intro (Ablauf unten)

Slam-Ablauf in der Zeit des Titel-Fensters:
  Slam (0–0.14 s)  Titel knallt von 1.9× auf 1×, Bewegungsunschärfe + RGB-Split
  Aufprall         weißer Flash, Lichtstrahlen, Wackeln, das schräge Band zieht auf
  Halten           Glanz-Streifen läuft über den Text, zwei kurze Glitches
  Raus (0.12 s)    Zoom 1→1.12, RGB-Split, ausblenden
Farben/Schrift/Logo kommen aus dem Preset ("intro"), Standard = Zeno (Neon-Violett, Chakra Petch).
"""
import base64
import io
import json
import math
import subprocess
from pathlib import Path

import numpy as np
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

from . import clips
from .config import PRESET_DIR

W, H, FPS = 1920, 1080, 60
SLAM, OUT = 0.14, 0.12
DEFAULT = {"logo": "", "font": "", "font_sub": "", "color": "#ff0000", "deep": "#5a0000", "sub_color": "#ff6b6b"}


def _style(preset: str) -> dict:
    try:
        data = json.loads((PRESET_DIR / f"{preset}.json").read_text(encoding="utf-8"))
        return {**DEFAULT, **data.get("intro", {})}
    except (OSError, ValueError):
        return dict(DEFAULT)


def _rgb(hexcol: str) -> tuple:
    h = hexcol.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def _font(name: str, size: int, fallback: str) -> ImageFont.FreeTypeFont:
    for cand in (PRESET_DIR / name if name else None, Path(r"C:\Windows\Fonts") / fallback):
        if cand and cand.is_file():
            return ImageFont.truetype(str(cand), size)
    return ImageFont.load_default()


def _spaced(draw, text, font, spacing):
    """Breite eines Texts mit Buchstabenabstand."""
    return sum(draw.textlength(ch, font=font) for ch in text) + spacing * max(0, len(text) - 1)


def _draw_spaced(draw, xy, text, font, spacing, fill):
    x, y = xy
    for ch in text:
        draw.text((x, y), ch, font=font, fill=fill)
        x += draw.textlength(ch, font=font) + spacing


def _keyed_logo(path: Path, size: int) -> Image.Image | None:
    """Logo ohne dunklen Hintergrund: Helligkeit -> Transparenz (Blitze/Glow bleiben, Schwarz verschwindet)."""
    if not path.is_file():
        return None
    im = Image.open(path).convert("RGBA")
    im.thumbnail((size, size), Image.LANCZOS)
    a = np.asarray(im).astype(np.float32)
    lum = a[..., :3].max(axis=2)
    alpha = np.clip((lum - 28) / 90, 0, 1) * (a[..., 3] / 255)
    a[..., 3] = alpha * 255
    return Image.fromarray(a.astype(np.uint8), "RGBA")


class TitleCard:
    """Baut die statischen Ebenen einmal; frame(t) setzt sie animiert zusammen."""

    def __init__(self, text: str, subtitle: str, duration: float, preset: str = "zenocity"):
        st = _style(preset)
        self.duration = max(0.6, duration)
        self.col, self.deep, self.subcol = _rgb(st["color"]), _rgb(st["deep"]), _rgb(st["sub_color"])
        text = (text or "").upper()[:24]
        subtitle = (subtitle or "").upper()[:60]
        big = _font(st["font"], 172 if len(text) <= 10 else 132, "bahnschrift.ttf")
        small = _font(st["font_sub"], 40, "bahnschrift.ttf")
        tmp = ImageDraw.Draw(Image.new("L", (10, 10)))
        tw = _spaced(tmp, text, big, 10)
        sw = _spaced(tmp, subtitle, small, 7)
        logo = _keyed_logo(PRESET_DIR / st["logo"], 300) if st["logo"] else None
        lw = logo.width + 30 if logo else 0
        block_w = lw + max(tw, sw)
        x0 = (W - block_w) / 2
        tx = x0 + lw
        ty = H / 2 - 120

        # Text-Ebene (weiß) + Untertitel
        self.text = Image.new("RGBA", (W, H))
        d = ImageDraw.Draw(self.text)
        _draw_spaced(d, (tx, ty), text, big, 10, (255, 255, 255, 255))
        _draw_spaced(d, (tx + 4, ty + 182 if len(text) <= 10 else ty + 146), subtitle, small, 7, (*self.subcol, 255))
        if logo:
            self.text.alpha_composite(logo, (int(x0), int(H / 2 - logo.height / 2 - 18)))
        # Neon-Glow (Farbe) hinter dem Text
        a = self.text.getchannel("A")
        glow = Image.new("RGBA", (W, H), (*self.col, 0))
        glow.putalpha(a.filter(ImageFilter.GaussianBlur(22)).point(lambda v: min(255, int(v * 1.6))))
        self.glow = glow
        self.mask = a                                           # für den Glanz-Streifen

        # Schräges Band (wie das Z) mit Neon-Kanten
        self.band = Image.new("RGBA", (W, H))
        bd = ImageDraw.Draw(self.band)
        top, bot, slant = H / 2 - 200, H / 2 + 175, 90
        bd.polygon([(0 + slant, top), (W, top), (W - slant, bot), (0, bot)], fill=(8, 5, 12, 200))
        grad = np.linspace(0, 1, W)
        fade = np.clip(np.minimum(grad, 1 - grad) * 5, 0, 1)    # an den Rändern auslaufen
        ba = np.asarray(self.band).copy()
        ba[..., 3] = (ba[..., 3] * fade[None, :]).astype(np.uint8)
        self.band = Image.fromarray(ba, "RGBA")
        edge = Image.new("RGBA", (W, H))
        ed = ImageDraw.Draw(edge)
        ed.line([(slant, top), (W, top)], fill=(*self.col, 255), width=4)
        ed.line([(0, bot), (W - slant, bot)], fill=(*self.col, 255), width=4)
        ea = np.asarray(edge).copy()
        ea[..., 3] = (ea[..., 3] * fade[None, :]).astype(np.uint8)
        edge = Image.fromarray(ea, "RGBA")
        self.band.alpha_composite(edge)
        eg = edge.filter(ImageFilter.GaussianBlur(10))
        self.band.alpha_composite(eg)

        # Lichtstrahlen beim Aufprall (vom Textzentrum)
        self.rays = Image.new("L", (W, H))
        rd = ImageDraw.Draw(self.rays)
        cx, cy = tx + tw / 2, ty + 90
        rng = np.random.default_rng(7)
        for ang in np.linspace(0, 2 * math.pi, 28, endpoint=False) + rng.uniform(0, 0.2, 28):
            r = rng.uniform(700, 1400)
            rd.polygon([(cx, cy), (cx + math.cos(ang - .02) * r, cy + math.sin(ang - .02) * r),
                        (cx + math.cos(ang + .02) * r, cy + math.sin(ang + .02) * r)], fill=int(rng.uniform(90, 200)))
        self.rays = self.rays.filter(ImageFilter.GaussianBlur(6))
        self.center = (cx, cy)
        self.glitch_t = [self.duration * 0.42, self.duration * 0.71] if self.duration > 1.0 else [self.duration * 0.5]

    # --- Animation -------------------------------------------------------------------------
    @staticmethod
    def _scaled(img: Image.Image, s: float, center) -> Image.Image:
        if abs(s - 1) < 1e-3:
            return img
        cx, cy = center
        return img.transform(img.size, Image.AFFINE, (1 / s, 0, cx - cx / s, 0, 1 / s, cy - cy / s), Image.BILINEAR)

    @staticmethod
    def _rgb_split(img: Image.Image, dx: int) -> Image.Image:
        if dx == 0:
            return img
        r, g, b, a = img.split()
        r = ImageChops.offset(r, dx, 0)
        b = ImageChops.offset(b, -dx, 0)
        a = ImageChops.lighter(a, ImageChops.lighter(ImageChops.offset(a, dx, 0), ImageChops.offset(a, -dx, 0)))
        return Image.merge("RGBA", (r, g, b, a))

    def frame(self, t: float) -> Image.Image:
        D = self.duration
        out = Image.new("RGBA", (W, H))
        if t < 0 or t > D:
            return out
        # Kinobalken
        bars = min(1.0, t / 0.15) * min(1.0, (D - t) / 0.15)
        if bars > 0:
            bh = int(118 * (1 - (1 - bars) ** 3))
            ImageDraw.Draw(out).rectangle([0, 0, W, bh], fill=(0, 0, 0, 255))
            ImageDraw.Draw(out).rectangle([0, H - bh, W, H], fill=(0, 0, 0, 255))
        # Band zieht nach dem Aufprall auf
        if t >= SLAM * 0.6:
            p = min(1.0, (t - SLAM * 0.6) / 0.18)
            band = self.band.copy()
            band.putalpha(band.getchannel("A").point(lambda v: int(v * p * min(1.0, (D - t) / OUT))))
            out.alpha_composite(band)

        # Titel: Slam, Halten, Raus
        if t < SLAM:
            p = t / SLAM
            scales = [1 + 0.9 * (1 - p) ** 2 * k for k in (1.15, 1.0, 0.85)]   # Bewegungsunschärfe
            alpha_k, split = min(1.0, p * 2.2), int(22 * (1 - p))
        elif t > D - OUT:
            p = (t - (D - OUT)) / OUT
            scales, alpha_k, split = [1 + 0.12 * p], 1 - p, int(26 * p)
        else:
            scales, alpha_k, split = [1.0], 1.0, 0
        # Wackeln nach dem Aufprall
        shake = 0.0 if t < SLAM else max(0.0, 1 - (t - SLAM) / 0.32)
        sx = int(math.sin(t * 91) * 16 * shake)
        sy = int(math.cos(t * 77) * 10 * shake)
        layer = Image.new("RGBA", (W, H))
        for s in scales:
            g = self._scaled(self.glow, s, self.center)
            tx = self._scaled(self.text, s, self.center)
            part = Image.alpha_composite(g, tx)
            if len(scales) > 1:
                part.putalpha(part.getchannel("A").point(lambda v: v // len(scales) + (v // 3 if s == 1 else 0)))
            layer.alpha_composite(part)
        # Glanz-Streifen über den Text (nur im Halten)
        if SLAM + 0.15 < t < D - OUT and D > 0.9:
            p = (t - SLAM - 0.15) / max(0.2, D - OUT - SLAM - 0.15)
            band_x = int(-300 + p * (W + 600))
            shine = Image.new("L", (W, H))
            ImageDraw.Draw(shine).polygon([(band_x, 0), (band_x + 90, 0), (band_x - 230, H), (band_x - 320, H)], fill=150)
            shine = ImageChops.multiply(shine.filter(ImageFilter.GaussianBlur(14)), self.mask)
            white = Image.new("RGBA", (W, H), (255, 255, 255, 0))
            white.putalpha(shine)
            layer.alpha_composite(white)
        # Glitch: horizontale Streifen versetzt + RGB-Split
        for gt in self.glitch_t:
            if gt <= t < gt + 0.06:
                arr = np.asarray(layer).copy()
                rng = np.random.default_rng(int(gt * 1000))
                for _ in range(7):
                    y0 = int(rng.uniform(H * .3, H * .7)); hgt = int(rng.uniform(8, 46))
                    arr[y0:y0 + hgt] = np.roll(arr[y0:y0 + hgt], int(rng.uniform(-60, 60)), axis=1)
                layer = Image.fromarray(arr, "RGBA")
                split = max(split, 12)
        layer = self._rgb_split(layer, split)
        if alpha_k < 1:
            layer.putalpha(layer.getchannel("A").point(lambda v: int(v * alpha_k)))
        out.alpha_composite(layer, (sx, sy))

        # Aufprall: Strahlen + weißer Flash
        if SLAM <= t < SLAM + 0.35:
            k = 1 - (t - SLAM) / 0.35
            rays = Image.new("RGBA", (W, H), (*self.col, 0))
            rays.putalpha(self.rays.point(lambda v: int(v * k * 0.55)))
            out.alpha_composite(rays)
        if SLAM <= t < SLAM + 0.12:
            k = 1 - (t - SLAM) / 0.12
            out.alpha_composite(Image.new("RGBA", (W, H), (255, 255, 255, int(170 * k))))
        return out


def _clamp(p: float) -> float:
    return min(1.0, max(0.0, p))


def _ease_out(p: float) -> float:
    return 1 - (1 - _clamp(p)) ** 3


def _ease_in(p: float) -> float:
    return _clamp(p) ** 3


def _ease_io(p: float) -> float:
    return 0.5 - math.cos(math.pi * _clamp(p)) / 2


def _fade(img: Image.Image, k: float) -> Image.Image:
    """Deckkraft einer RGBA-Ebene mit k (0..1) multiplizieren."""
    if k >= 0.999:
        return img
    img = img.copy()
    img.putalpha(img.getchannel("A").point(lambda v: int(v * k)))
    return img


class CleanCard:
    """Ruhige Titelkarte, mittig gestapelt: Logo, Titel, feine Linie, Untertitel.

    Rein (~1 s): Schleier dunkelt dezent ab, Logo und Titel kommen aus der Unschärfe, die Buchstaben
    rücken zusammen, die Linie wächst aus der Mitte, der Untertitel gleitet leicht nach oben.
    Halten: Buchstaben driften minimal auseinander, ein sanfter Glanz läuft einmal über den Titel.
    Raus (~0,5 s): weich unscharf und transparent, Buchstaben gehen etwas auseinander.
    """

    def __init__(self, text: str, subtitle: str, duration: float, preset: str = "zenocity"):
        st = _style(preset)
        self.duration = max(0.6, duration)
        self.col, self.subcol = _rgb(st["color"]), _rgb(st["sub_color"])
        self.title = (text or "").upper()[:24]
        self.subtitle = (subtitle or "").upper()[:60]
        self.big = _font(st["font"], 160 if len(self.title) <= 10 else 118, "bahnschrift.ttf")
        self.small = _font(st["font_sub"], 34, "bahnschrift.ttf")
        self.logo = _keyed_logo(PRESET_DIR / st["logo"], 180) if st["logo"] else None
        tb = self.big.getbbox(self.title or " ")
        sb = self.small.getbbox(self.subtitle or " ")
        self.t_off, t_h = tb[1], tb[3] - tb[1]
        self.s_off, s_h = sb[1], sb[3] - sb[1]
        lh = self.logo.height + 26 if self.logo else 0
        total = lh + t_h + 30 + 3 + 26 + s_h
        top = (H - total) / 2 - 12
        # alles Animierte liegt in einem Streifen (schneller als ganze 1920×1080 weichzeichnen)
        self.y0 = int(max(0, top - 70))
        self.ch = int(min(H, top + total + 70)) - self.y0
        self.logo_y = top - self.y0
        self.title_y = top + lh - self.y0
        self.line_y = self.title_y + t_h + 30
        self.sub_y = self.line_y + 3 + 26
        tmp = ImageDraw.Draw(Image.new("L", (10, 10)))
        self.line_w = max(260, min(760, _spaced(tmp, self.title, self.big, 14) * 0.6))
        self.sub_w = _spaced(tmp, self.subtitle, self.small, 6)
        # weicher dunkler Schleier hinter dem Block (auf 1/4 gerechnet, dann hochskaliert)
        q = Image.new("L", (W // 4, H // 4))
        cy = (top + total / 2) / 4
        rx, ry = max(_spaced(tmp, self.title, self.big, 14), self.sub_w) / 8 + 70, total / 8 + 45
        ImageDraw.Draw(q).ellipse([W / 8 - rx, cy - ry, W / 8 + rx, cy + ry], fill=255)
        self.scrim = q.filter(ImageFilter.GaussianBlur(34)).resize((W, H), Image.BILINEAR).point(lambda v: int(v * 0.5))

    def _glow(self, alpha: Image.Image, strength: float) -> Image.Image:
        small = alpha.resize((W // 4, self.ch // 4), Image.BILINEAR).filter(ImageFilter.GaussianBlur(5))
        g = Image.new("RGBA", (W, self.ch), (*self.col, 0))
        g.putalpha(small.resize((W, self.ch), Image.BILINEAR).point(lambda v: min(255, int(v * strength))))
        return g

    def frame(self, t: float) -> Image.Image:
        D = self.duration
        out = Image.new("RGBA", (W, H))
        if t < 0 or t > D:
            return out
        s = min(1.0, D / 3.2)                         # kurze Karte -> Einblendung schneller
        t_out = min(0.5, 0.22 * D)
        ex = _ease_in((t - (D - t_out)) / t_out)      # 0..1 in der Ausblende
        keep = 1 - ex

        # Schleier
        k = _ease_io(t / (0.8 * s)) * keep
        if k > 0.01:
            sc = Image.new("RGBA", (W, H), (0, 0, 0, 0))
            sc.putalpha(self.scrim.point(lambda v: int(v * k)))
            out.alpha_composite(sc)

        strip = Image.new("RGBA", (W, self.ch))
        # Logo: aus der Unschärfe, leicht wachsend
        if self.logo:
            p = _ease_out((t - 0.05 * s) / (0.9 * s))
            a = p * keep
            if a > 0.01:
                f = 0.93 + 0.07 * p + 0.03 * ex
                lg = self.logo.resize((max(1, int(self.logo.width * f)), max(1, int(self.logo.height * f))), Image.LANCZOS)
                r = 7 * (1 - p) + 6 * ex
                if r > 0.3:
                    lg = lg.filter(ImageFilter.GaussianBlur(r))
                cx, cy = W / 2, self.logo_y + self.logo.height / 2
                strip.alpha_composite(_fade(lg, a), (int(cx - lg.width / 2), int(cy - lg.height / 2)))

        # Titel: Buchstaben rücken zusammen, Unschärfe -> scharf, Neon-Glow
        p = _ease_out((t - 0.12 * s) / (1.1 * s))
        a = p * keep
        if a > 0.01 and self.title:
            spacing = 14 + 30 * (1 - p) + 6 * min(1.0, t / D) + 16 * ex
            layer = Image.new("RGBA", (W, self.ch))
            d = ImageDraw.Draw(layer)
            tw = _spaced(d, self.title, self.big, spacing)
            _draw_spaced(d, ((W - tw) / 2, self.title_y - self.t_off), self.title, self.big, spacing, (255, 255, 255, 255))
            mask = layer.getchannel("A")
            # Glanz: einmal sanft über den Titel (nur im Halten)
            h0, h1 = 1.35 * s, D - t_out - 0.15
            if h1 - h0 > 0.6 and h0 < t < h1:
                q = (t - h0) / (h1 - h0)
                bx = int((W - tw) / 2 - 260 + _ease_io(q) * (tw + 520))
                shine = Image.new("L", (W, self.ch))
                ImageDraw.Draw(shine).polygon([(bx, 0), (bx + 70, 0), (bx - 110, self.ch), (bx - 180, self.ch)], fill=120)
                shine = ImageChops.multiply(shine.filter(ImageFilter.GaussianBlur(18)), mask)
                tint = Image.new("RGBA", (W, self.ch), (*self.subcol, 0))
                tint.putalpha(shine)
                layer.alpha_composite(tint)
            glow = self._glow(mask, 1.25)
            glow.alpha_composite(layer)
            r = 9 * (1 - p) + 7 * ex
            if r > 0.3:
                glow = glow.filter(ImageFilter.GaussianBlur(r))
            strip.alpha_composite(_fade(glow, a))

        # Linie: wächst aus der Mitte
        p = _ease_out((t - 0.35 * s) / (0.9 * s))
        a = keep * min(1.0, p * 3)
        if a > 0.01:
            lw = self.line_w * p * (1 + 0.25 * ex)
            line = Image.new("RGBA", (W, self.ch))
            ImageDraw.Draw(line).rectangle([W / 2 - lw / 2, self.line_y, W / 2 + lw / 2, self.line_y + 2],
                                           fill=(*self.col, 255))
            glow = self._glow(line.getchannel("A"), 2.2)
            glow.alpha_composite(line)
            strip.alpha_composite(_fade(glow, a))

        # Untertitel: gleitet leicht nach oben
        p = _ease_out((t - 0.45 * s) / (0.85 * s))
        a = p * keep
        if a > 0.01 and self.subtitle:
            layer = Image.new("RGBA", (W, self.ch))
            sp = 6 + 4 * ex
            sw = _spaced(ImageDraw.Draw(layer), self.subtitle, self.small, sp)
            _draw_spaced(ImageDraw.Draw(layer), ((W - sw) / 2, self.sub_y - self.s_off + 16 * (1 - p)),
                         self.subtitle, self.small, sp, (*self.subcol, 255))
            if ex > 0.05:
                layer = layer.filter(ImageFilter.GaussianBlur(5 * ex))
            strip.alpha_composite(_fade(layer, a))

        out.alpha_composite(strip, (0, self.y0))
        return out


OWN_CHAR, OWN_LOGO = "charakter.png", "logo.png"   # eigenes Thumbnail-Intro: Ordner <Ausgabe>\Intro


def own_intro(folder: Path | None) -> tuple[Path, Path] | None:
    """Eigenes Thumbnail-Intro gefunden? (freigestellter Charakter + Logo im Intro-Ordner)"""
    if not folder:
        return None
    c, lg = Path(folder) / OWN_CHAR, Path(folder) / OWN_LOGO
    return (c, lg) if c.is_file() and lg.is_file() else None


def _trim(im: Image.Image) -> Image.Image:
    box = im.getchannel("A").getbbox()
    return im.crop(box) if box else im


class ThumbCard:
    """Thumbnail-Look: eigener Charakter groß mittig vorn (weißer Rand + Glow), Logo groß dahinter mit Gegenlicht.

    Rein (~1 s): Bild dunkelt ab, Gegenlicht geht auf, Logo kommt aus der Unschärfe und setzt sich (1.1× -> 1×),
                 Charakter gleitet leicht verzögert von unten rein und wird scharf.
    Halten: Logo zoomt ganz langsam, Charakter schwebt minimal, ein Glanz läuft einmal übers Logo.
    Raus (~0,5 s): weich unscharf und transparent, Charakter kommt etwas nach vorn – dann Drop.
    """

    CHAR_H, LOGO_H = 660, 770
    LIGHT = (205, 22, 40)          # Gegenlicht / Glow (ICA-Rot, heller)

    def __init__(self, char_path: Path, logo_path: Path, duration: float, light: tuple | None = None):
        from PIL import ImageEnhance
        self.duration = max(0.6, duration)
        light = light or self.LIGHT
        # Charakter: skalieren, etwas knackiger, weißer Rand + farbiger Glow
        ch = _trim(Image.open(char_path).convert("RGBA"))
        ch = ch.resize((max(1, round(ch.width * self.CHAR_H / ch.height)), self.CHAR_H), Image.LANCZOS)
        a = ch.getchannel("A")
        rgb = ImageEnhance.Color(ImageEnhance.Contrast(ch.convert("RGB")).enhance(1.08)).enhance(1.12)
        rgb = rgb.filter(ImageFilter.UnsharpMask(radius=2, percent=70, threshold=2))
        ch = rgb.convert("RGBA"); ch.putalpha(a)
        pad = 70
        canvas = Image.new("RGBA", (ch.width + 2 * pad, ch.height + 2 * pad))
        big_a = Image.new("L", canvas.size); big_a.paste(a, (pad, pad))
        stroke = big_a.filter(ImageFilter.MaxFilter(13)).filter(ImageFilter.GaussianBlur(1.2))
        glow = Image.new("RGBA", canvas.size, (*light, 0))
        glow.putalpha(stroke.filter(ImageFilter.GaussianBlur(24)).point(lambda v: min(255, int(v * 1.5))))
        canvas.alpha_composite(glow)
        white = Image.new("RGBA", canvas.size, (255, 255, 255, 0)); white.putalpha(stroke)
        canvas.alpha_composite(white)
        canvas.alpha_composite(ch, (pad, pad))
        self.char = canvas
        # Oberkörper (obere 45 %) genau in die Bildmitte, nicht die Box (ausgestrecktes Bein/Waffe)
        upper = np.asarray(a)[: int(a.height * 0.45)].astype(np.float32)
        cols = upper.sum(axis=0)
        self.focus_x = pad + (float((cols * np.arange(len(cols))).sum() / cols.sum()) if cols.sum() else a.width / 2)
        # Logo: skalieren, heller Rand-Schein, damit Schwarz vor dem Gegenlicht steht
        lg = _trim(Image.open(logo_path).convert("RGBA"))
        lg = lg.resize((max(1, round(lg.width * self.LOGO_H / lg.height)), self.LOGO_H), Image.LANCZOS)
        lp = 60
        lc = Image.new("RGBA", (lg.width + 2 * lp, lg.height + 2 * lp))
        la = Image.new("L", lc.size); la.paste(lg.getchannel("A"), (lp, lp))
        rim = Image.new("RGBA", lc.size, (255, 235, 235, 0))
        rim.putalpha(la.filter(ImageFilter.MaxFilter(5)).filter(ImageFilter.GaussianBlur(14)).point(lambda v: int(v * 0.55)))
        lc.alpha_composite(rim)
        lc.alpha_composite(lg, (lp, lp))
        self.logo = lc
        self.logo_c = (W / 2, 372)
        self.char_bottom = H + 40 + pad             # Füße knapp unter dem Rand, Kopf unter dem Logo-Schriftzug
        # Gegenlicht hinter dem Logo + Abdunklung zum Rand (auf 1/4 gerechnet)
        q = Image.new("L", (W // 4, H // 4))
        cx, cy = self.logo_c[0] / 4, self.logo_c[1] / 4
        ImageDraw.Draw(q).ellipse([cx - 150, cy - 105, cx + 150, cy + 105], fill=255)
        self.light = q.filter(ImageFilter.GaussianBlur(38)).resize((W, H), Image.BILINEAR)
        self.light_rgb = light
        v = Image.new("L", (W // 4, H // 4), 255)
        ImageDraw.Draw(v).ellipse([W / 8 - 330, H / 8 - 200, W / 8 + 330, H / 8 + 200], fill=150)
        self.shade = v.filter(ImageFilter.GaussianBlur(40)).resize((W, H), Image.BILINEAR)

    def frame(self, t: float) -> Image.Image:
        D = self.duration
        out = Image.new("RGBA", (W, H))
        if t < 0 or t > D:
            return out
        s = min(1.0, D / 3.2)
        t_out = min(0.5, 0.22 * D)
        ex = _ease_in((t - (D - t_out)) / t_out)
        keep = 1 - ex

        # Abdunkeln (Rand stärker) + rotes Gegenlicht, das sanft atmet
        k = _ease_io(t / (0.7 * s)) * keep
        if k > 0.01:
            sh = Image.new("RGBA", (W, H), (0, 0, 0, 0))
            sh.putalpha(self.shade.point(lambda v: int(v * 0.62 * k)))
            out.alpha_composite(sh)
            kl = k * (0.85 + 0.15 * math.sin(t * 2.2))
            li = Image.new("RGBA", (W, H), (*self.light_rgb, 0))
            li.putalpha(self.light.point(lambda v: int(v * 0.62 * kl)))
            out.alpha_composite(li)

        # Logo dahinter
        p = _ease_out(t / (1.0 * s))
        a = p * keep
        if a > 0.01:
            f = 1.10 - 0.10 * p + 0.025 * min(1.0, t / D) + 0.04 * ex
            lg = self.logo.resize((max(1, round(self.logo.width * f)), max(1, round(self.logo.height * f))), Image.BICUBIC)
            h0, h1 = 1.2 * s, D - t_out - 0.15
            if h1 - h0 > 0.6 and h0 < t < h1:
                q = _ease_io((t - h0) / (h1 - h0))
                bx = int(-150 + q * (lg.width + 300))
                shine = Image.new("L", lg.size)
                ImageDraw.Draw(shine).polygon([(bx, 0), (bx + 90, 0), (bx - 160, lg.height), (bx - 250, lg.height)], fill=95)
                shine = ImageChops.multiply(shine.filter(ImageFilter.GaussianBlur(22)), lg.getchannel("A"))
                wh = Image.new("RGBA", lg.size, (255, 255, 255, 0)); wh.putalpha(shine)
                lg.alpha_composite(wh)
            r = 12 * (1 - p) + 9 * ex
            if r > 0.3:
                lg = lg.filter(ImageFilter.GaussianBlur(r))
            cx, cy = self.logo_c
            out.alpha_composite(_fade(lg, a), (round(cx - lg.width / 2), round(cy - lg.height / 2)))

        # Charakter vorn: gleitet von unten rein, schwebt minimal
        p = _ease_out((t - 0.18 * s) / (0.85 * s))
        a = min(1.0, p * 1.6) * keep
        if a > 0.01:
            f = 0.94 + 0.06 * p + 0.012 * math.sin(t * 1.6) * p + 0.07 * ex
            cimg = self.char.resize((max(1, round(self.char.width * f)), max(1, round(self.char.height * f))), Image.BICUBIC)
            r = 9 * (1 - p) + 8 * ex
            if r > 0.3:
                cimg = cimg.filter(ImageFilter.GaussianBlur(r))
            x = round(W / 2 - self.focus_x * f)
            y = round(self.char_bottom - cimg.height + 140 * (1 - p))
            out.alpha_composite(_fade(cimg, a), (x, y))
        return out


def _card(text: str, subtitle: str, duration: float, preset: str, style: str, own_dir: Path | None = None):
    if style == "slam":
        return TitleCard(text, subtitle, duration, preset)
    own = own_intro(own_dir)
    if own:
        try:
            color = json.loads((Path(own_dir) / "intro.json").read_text(encoding="utf-8")).get("color")
            light = _rgb(color) if color else None
        except (OSError, ValueError):
            light = None
        return ThumbCard(own[0], own[1], duration, light)
    return CleanCard(text, "", duration, preset)          # ruhig: ohne Untertitel


def render(text: str, subtitle: str, duration: float, dst: Path, preset: str = "zenocity",
           style: str = "clean", own_dir: Path | None = None) -> Path:
    """Titelkarte als transparentes Video (QuickTime-RLE mit Alpha) für den overlay-Filter."""
    card = _card(text, subtitle, duration, preset, style, own_dir)
    n = max(1, int(round(card.duration * FPS)))
    proc = subprocess.Popen([clips.tool("ffmpeg"), "-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba",
                             "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-c:v", "qtrle", str(dst)],
                            stdin=subprocess.PIPE, creationflags=clips.NO_WINDOW | clips.BELOW_NORMAL)
    try:
        for i in range(n):
            proc.stdin.write(card.frame(i / FPS).tobytes())
    finally:
        proc.stdin.close()
        proc.wait()
    if proc.returncode:
        raise RuntimeError("Titelkarte konnte nicht erstellt werden")
    return dst


def preview_png(text: str, subtitle: str, preset: str = "zenocity", style: str = "clean",
                own_dir: Path | None = None) -> str:
    """Standbild (Halte-Phase) für die Vorschau in der App – als data:-URL."""
    if style == "slam":
        img = _card(text, subtitle, 1.4, preset, style).frame(0.6)
    else:
        img = _card(text, subtitle, 3.2, preset, style, own_dir).frame(1.15)   # alles eingeblendet, Glanz noch nicht
    img.thumbnail((960, 540))
    buf = io.BytesIO()
    img.save(buf, "PNG")
    return "data:image/png;base64," + base64.b64encode(buf.getvalue()).decode()

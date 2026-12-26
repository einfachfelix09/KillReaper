"""Zeichnet das App-Icon (Abzugsbügel, Abzug, Aufnahmepunkt) nach src-tauri/icons."""
import math
from pathlib import Path
from PIL import Image, ImageDraw

S = 2048
OUT = Path(__file__).resolve().parent.parent / 'src-tauri' / 'icons'


def curve(p, n=160):
    (a, b, c, d) = p
    for i in range(n + 1):
        t = i / n
        u = 1 - t
        yield t, *(u**3 * a[k] + 3 * u * u * t * b[k] + 3 * u * t * t * c[k] + t**3 * d[k] for k in (0, 1))


def draw():
    top, bottom = (150, 66, 240), (92, 26, 176)
    bg = Image.new('RGB', (1, S))
    for y in range(S):
        bg.putpixel((0, y), tuple(round(a + (b - a) * y / S) for a, b in zip(top, bottom)))
    mask = Image.new('L', (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle((64, 64, S - 64, S - 64), 440, fill=255)
    im = Image.new('RGBA', (S, S), (0, 0, 0, 0))
    im.paste(bg.resize((S, S)), (0, 0), mask)
    d = ImageDraw.Draw(im)
    ink = (255, 255, 255, 255)
    # Rahmen oben und Bügel darunter
    d.rounded_rectangle((400, 440, 1648, 1610), 600, outline=ink, width=150)
    d.rectangle((400, 440, 1000, 1000), fill=(0, 0, 0, 0))
    d.rectangle((1000, 440, 1648, 1000), fill=(0, 0, 0, 0))
    im.paste(bg.resize((S, S)).crop((400, 440, 1649, 1001)), (400, 440))
    d.rectangle((400, 520, 550, 1010), fill=ink)
    d.rectangle((1498, 520, 1648, 1010), fill=ink)
    d.rounded_rectangle((310, 440, 1738, 610), 85, fill=ink)
    # Abzug, nach unten schmaler
    for t, x, y in curve([(900, 580), (740, 820), (770, 1090), (1000, 1270)]):
        r = 115 - 50 * t
        d.ellipse((x - r, y - r, x + r, y + r), fill=ink)
    d.ellipse((1075, 790, 1365, 1080), fill=(255, 72, 88, 255))
    return im


im = draw()
im.resize((512, 512), Image.LANCZOS).save(OUT / 'icon.png')
sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
im.resize((256, 256), Image.LANCZOS).save(OUT / 'icon.ico', sizes=[(s, s) for s in sizes])

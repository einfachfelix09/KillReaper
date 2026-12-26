"""Baut icon.png, icon.ico und das Logo der Oberfläche aus den Bildern von tools/logo.py.

python tools/icon.py <gross.png> <klein.png>
Bis 32 Pixel wird das KR flach auf eine dunkle Platte gezeichnet, das Metall wäre dort nur Rauschen.
"""
import io
import struct
import sys
from pathlib import Path

from PIL import Image, ImageDraw

ZIEL = Path(__file__).parent.parent
FLACH = [([(0, 5), (1.25, 5), (1.25, 0), (0, -1.2)], '#a9adb6'),
         ([(2.45, 5), (4.0, 5), (2.8, 2.5), (4.0, 0), (2.45, 0), (1.4, 2.1), (1.4, 2.9)], '#ffffff'),
         ([(4.4, 0), (4.4, 5), (7.2, 5), (8.0, 4.2), (8.0, 2.7), (7.3, 1.9), (5.65, 1.9), (5.65, 2.95), (6.75, 2.95), (6.75, 3.9), (5.65, 3.9),
           (5.65, 0)], '#ffffff'),
         ([(6.0, 1.7), (7.3, 1.7), (8.3, -1.2), (7.0, 0)], '#a9adb6')]


def quadrat(bild, luft):
    b = bild.crop(bild.getbbox())
    s = round(max(b.size) * (1 + luft))
    q = Image.new('RGBA', (s, s))
    q.paste(b, ((s - b.width) // 2, (s - b.height) // 2))
    return q


def flach(s):
    n = 1024
    b = Image.new('RGBA', (n, n))
    d = ImageDraw.Draw(b)
    d.rounded_rectangle((0, 0, n - 1, n - 1), n * 0.16, '#1b1c20', '#6d7079', n // 28)
    k = n * 0.80 / 9.0
    for p, f in FLACH:
        d.polygon([(n / 2 + (x + 0.12 * y - 4.35) * k, n / 2 - (y - 1.9) * k * 1.22) for x, y in p], f)
    return b.resize((s, s), Image.LANCZOS)


gross, klein = (Image.open(p).convert('RGBA') for p in sys.argv[1:3])
voll, dicht = quadrat(gross, 0.02), quadrat(klein, 0.02)
icons = ZIEL / 'src-tauri/icons'
dicht.resize((512, 512), Image.LANCZOS).save(icons / 'icon.png', optimize=True)
voll.resize((512, 512), Image.LANCZOS).save(ZIEL / 'ui/logo.png', optimize=True)
bilder = [(s, flach(s) if s <= 32 else dicht.resize((s, s), Image.LANCZOS)) for s in (16, 20, 24, 32, 48, 64, 128, 256)]
kopf, daten = struct.pack('<HHH', 0, 1, len(bilder)), b''
for s, b in bilder:
    roh = io.BytesIO()
    b.save(roh, 'PNG')
    kopf += struct.pack('<BBBBHHII', s % 256, s % 256, 0, 0, 1, 32, len(roh.getvalue()), 6 + 16 * len(bilder) + len(daten))
    daten += roh.getvalue()
(icons / 'icon.ico').write_bytes(kopf + daten)

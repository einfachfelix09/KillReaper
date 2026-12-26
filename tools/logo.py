"""Rendert das KR-Logo mit Blender (Cycles) als PNG mit Transparenz.

blender -b --factory-startup -P tools/logo.py -- <ziel.png> <groesse> <samples> [klein]
„klein“ lässt die Splitter weg und macht den Rand kräftiger, für Icons bis 48 Pixel.
"""
import math
import random
import sys

import bpy
from mathutils import Vector

ZIEL, RES, SAMPLES = sys.argv[sys.argv.index('--') + 1:][0], *map(int, sys.argv[sys.argv.index('--') + 1:][1:3])
KLEIN = 'klein' in sys.argv
SCHRAEG = 0.2
RAND = 0.24 if KLEIN else 0.15

bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
random.seed(7)

K_KLINGE = [(-0.1, 5.0), (1.08, 5.0), (1.08, 0.9), (-0.1, -1.5)]
K_ARME = [(2.5, 5.0), (3.95, 5.0), (2.72, 2.72), (3.75, 0.55), (2.4, 0.55), (1.4, 2.35), (1.4, 3.05)]
R_BOGEN = [(4.2, 0.0), (4.2, 5.0), (7.0, 5.0), (7.75, 4.25), (7.75, 2.75), (7.1, 2.1), (5.75, 2.1), (5.75, 3.1), (6.55, 3.1), (6.55, 3.95),
           (5.4, 3.95), (5.4, 0.0)]
R_KLINGE = [(5.8, 1.78), (7.05, 1.78), (8.5, -1.5), (6.95, -0.3)]
TEILE = [('K1', K_KLINGE, 1), ('K2', K_ARME, 0), ('R1', R_BOGEN, 0), ('R2', R_KLINGE, 1)]


def flaeche(p):
    return sum(p[i][0] * p[(i + 1) % len(p)][1] - p[(i + 1) % len(p)][0] * p[i][1] for i in range(len(p))) / 2


def ccw(p):
    return p if flaeche(p) > 0 else p[::-1]


def versatz(p, d):
    """Rand um d nach innen (negativ: nach außen) schieben, mit begrenzten Spitzen."""
    n, linien, out = len(p), [], []
    for i in range(n):
        a, b = Vector(p[i]), Vector(p[(i + 1) % n])
        e = (b - a).normalized()
        linien.append((a + Vector((-e.y, e.x)) * d, e))
    for i in range(n):
        (p1, e1), (p2, e2) = linien[i - 1], linien[i]
        c = e1.x * e2.y - e1.y * e2.x
        w = p2 - p1
        out.append(tuple(p2) if abs(c) < 1e-4 else tuple(p1 + e1 * ((w.x * e2.y - w.y * e2.x) / c)))
    return out


def neigen(p):
    return [(x + SCHRAEG * y, y) for x, y in p]


ecken = [v for _, p, _ in TEILE for v in versatz(ccw(neigen(p)), -RAND)]
X0, X1, Y0, Y1 = min(v[0] for v in ecken), max(v[0] for v in ecken), min(v[1] for v in ecken), max(v[1] for v in ecken)
MX, MY = (X0 + X1) / 2, (Y0 + Y1) / 2


def form(p):
    return ccw([(x - MX, y - MY) for x, y in neigen(p)])


def koerper(name, poly, ringe, mats, idx, fase):
    n, verts, faces, mat = len(poly), [], [], []
    for d, z in ringe:
        verts += [(x, y, z) for x, y in versatz(poly, d)]
    for r in range(len(ringe) - 1):
        for i in range(n):
            j = (i + 1) % n
            faces.append((r * n + i, r * n + j, (r + 1) * n + j, (r + 1) * n + i))
            mat.append(idx[r])
    faces += [tuple((len(ringe) - 1) * n + i for i in range(n)), tuple(reversed(range(n)))]
    mat += [idx[-1], idx[0]]
    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    for m in mats:
        me.materials.append(m)
    for f, k in zip(me.polygons, mat):
        f.material_index = k
    ob = bpy.data.objects.new(name, me)
    sc.collection.objects.link(ob)
    ob.parent = wurzel
    if fase:
        b = ob.modifiers.new('fase', 'BEVEL')
        b.width, b.segments, b.limit_method, b.angle_limit, b.use_clamp_overlap = fase, 2, 'ANGLE', math.radians(12), True
    return ob


def metall(name, unten, oben, rau):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bs = next(n for n in nt.nodes if n.type == 'BSDF_PRINCIPLED')
    bs.inputs['Metallic'].default_value = 1
    neu, link = nt.nodes.new, nt.links.new
    tc, sp, mr, cr = neu('ShaderNodeTexCoord'), neu('ShaderNodeSeparateXYZ'), neu('ShaderNodeMapRange'), neu('ShaderNodeValToRGB')
    mr.inputs[1].default_value, mr.inputs[2].default_value = -3.0, 3.0
    cr.color_ramp.elements[0].color, cr.color_ramp.elements[1].color = (unten, unten, unten * 1.03, 1), (oben, oben, oben * 1.02, 1)
    link(tc.outputs['Object'], sp.inputs[0])
    link(sp.outputs[1], mr.inputs[0])
    link(mr.outputs[0], cr.inputs[0])
    link(cr.outputs[0], bs.inputs['Base Color'])
    gross, fein, mp = neu('ShaderNodeTexNoise'), neu('ShaderNodeTexNoise'), neu('ShaderNodeMapping')
    gross.inputs['Scale'].default_value, gross.inputs['Detail'].default_value = 0.8, 0
    fein.inputs['Scale'].default_value, fein.inputs['Detail'].default_value = 14, 6
    mp.inputs['Rotation'].default_value, mp.inputs['Scale'].default_value = (0, 0, 0.9), (0.35, 3.2, 1)
    link(tc.outputs['Object'], gross.inputs['Vector'])
    link(tc.outputs['Object'], mp.inputs['Vector'])
    link(mp.outputs[0], fein.inputs['Vector'])
    b1, b2, rr = neu('ShaderNodeBump'), neu('ShaderNodeBump'), neu('ShaderNodeMapRange')
    b1.inputs['Strength'].default_value, b1.inputs['Distance'].default_value = 1.0, 0.048
    b2.inputs['Strength'].default_value, b2.inputs['Distance'].default_value = 0.03, 0.004
    link(gross.outputs[0], b1.inputs['Height'])
    link(fein.outputs[0], b2.inputs['Height'])
    link(b1.outputs[0], b2.inputs['Normal'])
    link(b2.outputs[0], bs.inputs['Normal'])
    rr.inputs[3].default_value, rr.inputs[4].default_value = rau * 0.6, rau * 1.7
    link(fein.outputs[0], rr.inputs[0])
    link(rr.outputs[0], bs.inputs['Roughness'])
    return m


def leuchten(name, farbe, kraft):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    nt.nodes.clear()
    e, o = nt.nodes.new('ShaderNodeEmission'), nt.nodes.new('ShaderNodeOutputMaterial')
    e.inputs[0].default_value, e.inputs[1].default_value = (*farbe, 1), kraft
    nt.links.new(e.outputs[0], o.inputs[0])
    return m


wurzel = bpy.data.objects.new('wurzel', None)
sc.collection.objects.link(wurzel)
wurzel.rotation_euler = (math.radians(-9), math.radians(11), 0)
chrom = metall('chrom', 0.62, 0.97, 0.10)
stahl = metall('stahl', 0.10, 0.34, 0.15)
seite = metall('seite', 0.05, 0.22, 0.22)
dunkel = metall('dunkel', 0.015, 0.045, 0.25)
kante = leuchten('kante', (0.86, 0.90, 1.0), 1.5)

for name, poly, vorn in TEILE:
    p = form(poly)
    koerper(name, p, [(0, -0.62), (0, 0.0), (0.07, 0.07), (0.235, 0.20), (0.262, 0.165)], [chrom, stahl, seite],
            [2, 0 if vorn else 2, vorn, vorn, vorn], 0.012)
    koerper('platte' + name, versatz(p, -RAND), [(0, -0.80), (0, -0.46), (0.05 if KLEIN else 0.035, -0.42)], [dunkel, kante], [1, 1, 0], 0)

if not KLEIN:
    mitte = Vector((4.6, 2.2))
    for k, (x, y, g) in enumerate([(8.75, 5.35, .30), (9.05, 4.45, .16), (8.75, 3.35, .24), (9.15, 2.3, .13), (8.35, 1.1, .22), (8.0, 5.9, .13),
                                   (2.3, -0.75, .26), (3.5, -0.95, .14), (5.0, -1.0, .20), (-0.9, 4.3, .22), (-0.85, 3.0, .12), (0.9, -1.35, .12)]):
        h = Vector(form([(x, y), (x + 1, y), (x, y + 1)])[0])
        d = (Vector((x, y)) - mitte).normalized()
        q, j = Vector((-d.y, d.x)), random.uniform(-0.35, 0.35)
        dreieck = ccw([tuple(d * g * 1.35 + q * g * j), tuple(-d * g * 0.7 + q * g * 0.62), tuple(-d * g * 0.45 - q * g * 0.62)])
        ob = koerper(f's{k}', dreieck, [(0, -g * 0.45), (0, 0), (g * 0.16, g * 0.14)], [stahl if k % 3 == 1 else chrom, kante, seite], [2, 1, 0], 0.004)
        ob.location = (h.x, h.y, random.uniform(-0.5, 0.35))
        ob.rotation_euler = [random.uniform(-0.35, 0.35) for _ in range(3)]

kam = bpy.data.objects.new('kamera', bpy.data.cameras.new('kamera'))
sc.collection.objects.link(kam)
kam.location, sc.camera = (0, 0, 24), kam
kam.data.lens = 36 * 24 / ((X1 - X0) * (1.06 if KLEIN else 1.22))


def lichtkasten(ort, groesse, hell, watt):
    l = bpy.data.lights.new('licht', 'AREA')
    l.shape, l.size, l.size_y, l.color, l.energy = 'RECTANGLE', *groesse, hell, watt
    o = bpy.data.objects.new('licht', l)
    sc.collection.objects.link(o)
    o.location, o.visible_camera = ort, False
    o.rotation_euler = (-Vector(ort)).to_track_quat('-Z', 'Y').to_euler()


lichtkasten((-3, 9, 9), (12, 2.4), (1, 1, 1), 2600)
lichtkasten((-10, 2, 6), (1.6, 10), (0.96, 0.98, 1), 1500)
lichtkasten((10, 3, 5), (2.2, 10), (0.88, 0.93, 1), 1300)
lichtkasten((2, -10, 7), (12, 2.0), (0.90, 0.94, 1), 900)

welt = bpy.data.worlds.new('welt')
sc.world, welt.use_nodes = welt, True
nt = welt.node_tree
neu, link = nt.nodes.new, nt.links.new
bg = next(n for n in nt.nodes if n.type == 'BACKGROUND')
tc, wv, cr = neu('ShaderNodeTexCoord'), neu('ShaderNodeTexWave'), neu('ShaderNodeValToRGB')
wv.bands_direction, wv.wave_profile = 'DIAGONAL', 'SIN'
wv.inputs['Scale'].default_value, wv.inputs['Distortion'].default_value, wv.inputs['Detail Scale'].default_value = 0.9, 2.2, 1.2
for ort, v in ((0.30, 0.03), (0.48, 0.17), (0.72, 0.44)):
    cr.color_ramp.elements.new(ort).color = (v, v, v * 1.04, 1)
cr.color_ramp.elements[0].color, cr.color_ramp.elements[-1].color = (0.01, 0.01, 0.011, 1), (1, 1, 1, 1)
link(tc.outputs['Generated'], wv.inputs['Vector'])
link(wv.outputs['Fac'], cr.inputs[0])
link(cr.outputs[0], bg.inputs[0])
bg.inputs[1].default_value = 1.5

r = sc.render
r.engine = 'CYCLES'
pr = bpy.context.preferences.addons['cycles'].preferences
pr.compute_device_type = 'OPTIX'
pr.get_devices()
for d in pr.devices:
    d.use = d.type == 'OPTIX'
sc.cycles.device, sc.cycles.samples, sc.cycles.use_denoising, sc.cycles.max_bounces = 'GPU', SAMPLES, True, 6
r.film_transparent = True
r.resolution_x = r.resolution_y = RES
r.image_settings.file_format, r.image_settings.color_mode = 'PNG', 'RGBA'
sc.view_settings.view_transform = 'Standard'
r.filepath = ZIEL
bpy.ops.render.render(write_still=True)

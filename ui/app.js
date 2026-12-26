const T = window.__TAURI__;
const call = (name, args) => T.core.invoke(name, args);
const on = (name, fn) => T.event.listen(name, (e) => fn(e.payload));
const src = (path) => T.core.convertFileSrc(path);
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text != null) e.textContent = text;
  return e;
};
const icon = (name) => el('i', `fa-solid ${name}`);

let cfg = null, info = null, items = [], filter = '', picks = [], cur = null;
const live = { from: 0, to: 0 };

function say(text, bad) {
  const d = el('div', bad ? 'is-err' : '', text);
  $('msgs').append(d);
  setTimeout(() => d.remove(), bad ? 7000 : 3500);
}
const guard = (fn) => async (...a) => { try { return await fn(...a); } catch (e) { say(String(e), true); } };

const clock = (s) => {
  s = Math.max(0, s || 0);
  const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60, x = String(Math.floor(s % 60)).padStart(2, '0');
  return h ? `${h}:${String(m).padStart(2, '0')}:${x}` : `${m}:${x}`;
};
const mb = (b) => b > 1e9 ? `${(b / 1e9).toFixed(1).replace('.', ',')} GB` : `${Math.max(1, Math.round(b / 1e6))} MB`;
const killText = (n) => `${n} ${n === 1 ? 'Kill' : 'Kills'}`;
const when = (it) => new Date(it.time * 1000);
const title = (it) => {
  const n = it.meta.kills.length;
  if (it.kind === 'bild') return 'Bild';
  if (it.kind === 'montage') return 'Montage';
  if (it.kind === 'aufnahme') return 'Aufnahme';
  return n ? killText(n) : 'Clip';
};

// --- Seiten ---
function show(page) {
  document.querySelectorAll('.page').forEach((p) => p.classList.toggle('is-on', p.id === `page-${page}`));
  document.querySelectorAll('#nav button').forEach((b) => b.classList.toggle('is-on', b.dataset.page === page));
  $('chip').textContent = { clips: 'Clips', montage: 'Montage', settings: 'Einstellungen' }[page];
  if (page === 'montage') { drawMontage(); drawMusic(); }
  if (page === 'settings') refreshInfo().then(drawSettings);
}
$('nav').onclick = (e) => { const b = e.target.closest('button'); if (b) show(b.dataset.page); };

// --- Vorschaubilder: höchstens 3 gleichzeitig, nur Sichtbares ---
const thumbs = new Map();
let busy = 0;
const queue = [];
function pump() {
  while (busy < 3 && queue.length) {
    const [path, img] = queue.shift();
    if (!img.isConnected) continue;
    busy++;
    call('thumb', { path }).then((p) => { thumbs.set(path, src(p)); img.src = thumbs.get(path); }).catch(() => {}).finally(() => { busy--; pump(); });
  }
}
const seen = new IntersectionObserver((list) => {
  for (const e of list) if (e.isIntersecting) { seen.unobserve(e.target); queue.push([e.target.dataset.path, e.target]); }
  pump();
}, { rootMargin: '300px' });
function thumb(path) {
  const img = el('img');
  img.alt = '';
  if (thumbs.has(path)) img.src = thumbs.get(path);
  else { img.dataset.path = path; seen.observe(img); }
  return img;
}

// --- Bibliothek ---
function dayName(d) {
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(new Date()) - day(d)) / 864e5);
  return diff === 0 ? 'Heute' : diff === 1 ? 'Gestern' : d.toLocaleDateString('de-DE', { weekday: 'long', day: '2-digit', month: '2-digit', year: 'numeric' });
}
function card(it) {
  const c = el('div', 'card'), pic = el('div', 'pic'), m = it.meta;
  c.tabIndex = 0;
  c.classList.toggle('is-pick', picks.includes(it.path));
  pic.append(thumb(it.path));
  if (it.kind !== 'bild') {
    if (m.kills.length) { const k = el('div', 'kills'); k.append(icon('fa-crosshairs'), String(m.kills.length)); pic.append(k); }
    if (m.duration) {
      pic.append(el('div', 'len', clock(m.duration)));
      const s = el('div', 'strip');
      for (const k of m.kills) { const b = el('b'); b.style.left = `${k / m.duration * 100}%`; s.append(b); }
      pic.append(s);
    }
    const add = el('button', 'add');
    add.title = 'Zur Montage';
    add.append(icon(picks.includes(it.path) ? 'fa-check' : 'fa-plus'));
    add.onclick = (e) => { e.stopPropagation(); togglePick(it.path); };
    if (it.kind !== 'montage') pic.append(add);
  }
  const cap = el('div', 'cap');
  if (m.share) cap.append(icon('fa-link'));
  cap.append(el('b', '', title(it)), el('span', '', when(it).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })));
  c.append(pic, cap);
  c.onclick = () => openViewer(it);
  c.onkeydown = (e) => { if (e.key === 'Enter' && e.target === c) openViewer(it); };
  return c;
}
function drawGrid() {
  const q = $('search').value.trim().toLowerCase(), grid = $('grid'), top = grid.scrollTop;
  const list = items.filter((i) => (!filter || (filter === 'kill' ? i.meta.kills.length && i.kind !== 'montage' : i.kind === filter))
    && (!q || `${i.name} ${title(i)} ${when(i).toLocaleDateString('de-DE')} ${i.path}`.toLowerCase().includes(q)));
  grid.replaceChildren();
  if (!list.length) {
    const e = el('div', 'zc-empty');
    e.append(icon('fa-film'), items.length ? 'Nichts gefunden' : 'Noch keine Clips. Kills werden automatisch gespeichert.');
    grid.append(e);
    return;
  }
  let day = '', box = null, head = null, n = 0;
  for (const it of list) {
    const d = dayName(when(it));
    if (d !== day) {
      day = d; n = 0;
      head = el('h2', 'zc-sec day', d); head.append(el('em'));
      box = el('div', 'cards');
      grid.append(head, box);
    }
    head.lastChild.textContent = ++n;
    box.append(card(it));
  }
  grid.scrollTop = top;
}
const load = guard(async () => {
  items = await call('list');
  picks = picks.filter((p) => items.some((i) => i.path === p));
  drawGrid(); drawPicks();
  if ($('page-montage').classList.contains('is-on')) drawMontage();
});
$('search').oninput = drawGrid;
$('filter').onclick = (e) => {
  const b = e.target.closest('button');
  if (!b) return;
  filter = b.dataset.f;
  [...$('filter').children].forEach((x) => x.classList.toggle('is-on', x === b));
  drawGrid();
};
$('openDir').onclick = guard(() => call('reveal', { path: null }));
$('doClip').onclick = guard(() => call('clip_now'));
$('doShot').onclick = guard(() => call('screenshot'));
$('doRecord').onclick = guard(() => call('toggle_record'));

// --- Status ---
let st = null;
const refreshStatus = guard(async () => {
  st = await call('status');
  const rec = st.recording != null, l = $('live');
  l.className = `zc-live ${rec ? 'is-rec' : st.buffer ? 'is-on' : ''}`;
  l.lastElementChild.textContent = rec ? `Aufnahme ${clock(st.recording)}` : st.buffer ? `Puffer läuft · ${st.width}×${st.height}` : st.waiting ? 'Wartet auf FiveM' : cfg && !cfg.replay_on ? 'Puffer aus' : 'Startet';
  $('doRecord').classList.toggle('is-rec', rec);
  $('doRecord').querySelector('span').textContent = rec ? 'Aufnahme beenden' : 'Aufnahme starten';
  $('doRecord').disabled = $('doClip').disabled = !st.buffer;
});
setInterval(() => { if (!document.hidden) refreshStatus(); }, 1000);

// --- Ansehen ---
const video = () => $('vwStage').querySelector('video');
function drawTimeline() {
  const v = video(), d = cur.meta.duration || 1, pct = (t) => `${Math.min(100, t / d * 100)}%`;
  $('tlCut').style.left = pct(live.from);
  $('tlCut').style.width = pct(live.to - live.from);
  document.querySelector('.tl-h[data-h=from]').style.left = pct(live.from);
  document.querySelector('.tl-h[data-h=to]').style.left = pct(live.to);
  $('tlPos').style.left = pct(v ? v.currentTime : 0);
  $('vwClock').textContent = `${clock(v ? v.currentTime : 0)} / ${clock(d)}`;
  $('vwTrim').disabled = live.from < 0.05 && live.to > d - 0.05;
}
function drawMarks() {
  const d = cur.meta.duration || 1, box = $('tlMarks');
  box.replaceChildren();
  const add = (t, dead) => {
    const b = el('b', dead ? 'is-death' : '');
    b.style.left = `${t / d * 100}%`;
    b.title = dead ? `Tod bei ${clock(t)}` : `Kill bei ${clock(t)} (Rechtsklick entfernt)`;
    b.append(el('i', `fa-solid ${dead ? 'fa-skull' : 'fa-crosshairs'}`));
    b.onpointerdown = (e) => { if (e.button === 0) { e.stopPropagation(); video().currentTime = Math.max(0, t - 1.5); } };
    if (!dead) b.oncontextmenu = guard(async (e) => { e.preventDefault(); await saveKills(cur.meta.kills.filter((k) => k !== t)); });
    box.append(b);
  };
  cur.meta.kills.forEach((k) => add(k, false));
  cur.meta.deaths.forEach((k) => add(k, true));
  $('vwInfo').textContent = [cur.meta.width ? `${cur.meta.width}×${cur.meta.height}` : '', cur.kind === 'bild' ? '' : killText(cur.meta.kills.length), mb(cur.size), when(cur).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' })].filter(Boolean).join(' · ');
}
async function saveKills(kills) {
  await call('set_kills', { path: cur.path, kills });
  cur.meta.kills = kills.sort((a, b) => a - b);
  cur.meta.scanned = true;
  drawMarks(); drawGrid();
}
function drawShare() {
  $('vwShare').querySelector('span').textContent = cur.meta.share ? 'Link kopieren' : 'Hochladen + Link';
  $('vwUnshare').hidden = !cur.meta.share;
}
const openViewer = guard(async (it) => {
  cur = it;
  const pic = it.kind === 'bild';
  $('vwName').textContent = title(it);
  $('vwStage').replaceChildren();
  for (const id of ['vwTime', 'vwTrim', 'vwMark', 'vwScan']) $(id).hidden = pic;
  $('vwCopy').hidden = !pic;
  $('vwShare').disabled = false;
  $('viewer').hidden = false;
  drawShare(); drawMarks();
  if (pic) { const i = el('img'); i.src = src(it.path); $('vwStage').append(i); return; }
  if (!it.meta.duration) it.meta = await call('details', { path: it.path });
  if (cur !== it) return;
  live.from = 0; live.to = it.meta.duration;
  const v = el('video');
  v.src = src(it.path);
  v.volume = 0.7;
  v.muted = localStorage.muted === '1';
  v.onclick = playPause;
  v.onplay = v.onpause = () => { $('vwPlay').firstElementChild.className = `fa-solid ${v.paused ? 'fa-play' : 'fa-pause'}`; };
  v.onerror = () => say('Das Video lässt sich nicht abspielen', true);
  $('vwStage').append(v);
  $('vwMute').firstElementChild.className = `fa-solid ${v.muted ? 'fa-volume-xmark' : 'fa-volume-high'}`;
  drawMarks(); drawTimeline();
  v.play().catch(() => {});
  const tick = () => {
    if (!v.isConnected) return;
    if (!v.paused && live.to < cur.meta.duration - 0.05 && v.currentTime >= live.to) v.currentTime = live.from;
    drawTimeline();
    requestAnimationFrame(tick);
  };
  tick();
});
function closeViewer() {
  const v = video();
  if (v) { v.pause(); v.removeAttribute('src'); v.load(); }
  $('vwStage').replaceChildren();
  $('viewer').hidden = true;
  cur = null;
}
function playPause() { const v = video(); if (v) v.paused ? v.play() : v.pause(); }
function jump(dir) {
  const v = video(), t = v.currentTime + 1.5, k = cur.meta.kills;
  const hit = dir > 0 ? k.find((x) => x > t + 0.2) : [...k].reverse().find((x) => x < t - 0.7);
  if (hit != null) v.currentTime = Math.max(0, hit - 1.5);
}
$('vwPlay').onclick = playPause;
$('vwPrev').onclick = () => jump(-1);
$('vwNext').onclick = () => jump(1);
$('vwMute').onclick = () => { const v = video(); v.muted = !v.muted; localStorage.muted = v.muted ? '1' : '0'; $('vwMute').firstElementChild.className = `fa-solid ${v.muted ? 'fa-volume-xmark' : 'fa-volume-high'}`; };
$('vwClose').onclick = closeViewer;
$('viewer').onpointerdown = (e) => { if (e.target === $('viewer')) closeViewer(); };
$('tl').onpointerdown = (e) => {
  if (e.button) return;
  const h = e.target.dataset.h, box = $('tl').getBoundingClientRect(), d = cur.meta.duration, v = video();
  const move = (x) => {
    const t = Math.min(d, Math.max(0, (x.clientX - box.left) / box.width * d));
    if (h === 'from') live.from = Math.min(t, live.to - 0.5);
    else if (h === 'to') live.to = Math.max(t, live.from + 0.5);
    v.currentTime = h === 'from' ? live.from : t;
    drawTimeline();
  };
  move(e);
  $('tl').setPointerCapture(e.pointerId);
  $('tl').onpointermove = move;
  $('tl').onpointerup = $('tl').onpointercancel = () => { $('tl').onpointermove = null; };
};
$('vwFile').onclick = guard(async () => {
  const b = $('vwFile'), t = b.querySelector('span');
  b.disabled = true; t.textContent = 'Wird vorbereitet …';
  try { await call('copy_file', { path: cur.path }); say('Kopiert. In Discord Strg+V drücken.'); } finally { b.disabled = false; t.textContent = 'Für Discord kopieren'; }
});
$('vwShare').onclick = guard(async () => {
  const it = cur;
  if (!it.meta.share) {
    if (!info.user) { await login(); if (!info.user) return; }
    $('vwShare').disabled = true;
    try { it.meta.share = await call('upload', { path: it.path, title: title(it) }); } finally { $('vwShare').disabled = false; if (cur === it) drawShare(); }
    drawGrid();
  }
  await call('copy_text', { text: it.meta.share.url });
  say('Link kopiert. Einfach in Discord einfügen.');
});
$('vwUnshare').onclick = guard(async () => { const it = cur; await call('unshare', { path: it.path }); it.meta.share = null; if (cur === it) drawShare(); drawGrid(); say('Link gelöscht'); });
$('vwCopy').onclick = guard(async () => { await call('copy_image', { path: cur.path }); say('Bild kopiert'); });
$('vwTrim').onclick = guard(async () => {
  $('vwTrim').disabled = true;
  await call('trim', { path: cur.path, from: live.from, to: live.to });
  say('Ausschnitt gespeichert');
  await load();
});
$('vwMark').onclick = guard(() => saveKills([...cur.meta.kills, Math.round(video().currentTime * 1000) / 1000]));
$('vwScan').onclick = guard(async () => {
  const it = cur;
  $('vwScan').disabled = true;
  try { it.meta = { ...it.meta, ...await call('find_kills', { path: it.path }) }; } finally { $('vwScan').disabled = false; }
  if (cur === it) drawMarks();
  drawGrid();
  say(`${killText(it.meta.kills.length)} gefunden`);
});
$('vwDir').onclick = guard(() => call('reveal', { path: cur.path }));
$('vwDel').onclick = guard(async () => { const p = cur.path; closeViewer(); await call('delete', { path: p }); say('In den Papierkorb verschoben'); await load(); });
on('upload', (p) => { if (cur && cur.path === p.path) $('vwShare').querySelector('span').textContent = `${p.text} ${p.value > 0 && p.value < 1 ? `${Math.round(p.value * 100)} %` : '…'}`; });

// --- Montage ---
const mt = { tall: false, height: 1080, music: null, own: [] };
function togglePick(path) {
  picks = picks.includes(path) ? picks.filter((p) => p !== path) : [...picks, path];
  drawPicks(); drawGrid();
}
function drawPicks() { $('pickCount').hidden = !picks.length; $('pickCount').textContent = picks.length; }
function drawMontage() {
  const box = $('mtList');
  box.replaceChildren();
  const list = picks.map((p) => items.find((i) => i.path === p)).filter(Boolean);
  const kills = list.reduce((n, i) => n + i.meta.kills.length, 0);
  $('mtInfo').textContent = list.length ? `${list.length} Clips · ${killText(kills)}` : '';
  $('mtGo').disabled = !list.length;
  if (!list.length) {
    const e = el('div', 'zc-empty');
    e.append(icon('fa-scissors'), 'Wähle unter Clips mit + aus, was in die Montage soll');
    box.append(e);
    return;
  }
  list.forEach((it, n) => {
    const r = el('div', 'row'), t = el('div', 'grow');
    t.append(el('b', '', title(it)), el('small', '', `${when(it).toLocaleString('de-DE', { dateStyle: 'short', timeStyle: 'short' })} · ${it.meta.scanned || it.meta.kills.length ? killText(it.meta.kills.length) : 'Kills werden beim Erstellen gesucht'}`));
    const btn = (ic, name, fn, off) => { const b = el('button'); b.title = name; b.disabled = !!off; b.append(icon(ic)); b.onclick = fn; return b; };
    const swap = (d) => () => { [picks[n], picks[n + d]] = [picks[n + d], picks[n]]; drawMontage(); };
    r.append(thumb(it.path), t, btn('fa-arrow-up', 'Nach oben', swap(-1), n === 0), btn('fa-arrow-down', 'Nach unten', swap(1), n === list.length - 1), btn('fa-xmark', 'Entfernen', () => { togglePick(it.path); drawMontage(); }));
    box.append(r);
  });
}
const drawMusic = guard(async () => {
  const list = [null, ...new Set([...mt.own, ...await call('music')])];
  $('mtMusic').replaceChildren(...list.map((p) => {
    const b = el('button', p === mt.music ? 'is-on' : '', p ? p.split(/[\\/]/).pop().replace(/\.\w+$/, '') : 'Ohne Musik');
    b.onclick = () => { mt.music = p; drawMusic(); };
    return b;
  }));
});
$('mtPick').onclick = guard(async () => {
  const p = await T.dialog.open({ filters: [{ name: 'Musik', extensions: ['mp3', 'wav', 'm4a', 'ogg', 'flac'] }] });
  if (p) { mt.own.unshift(p); mt.music = p; drawMusic(); }
});
const seg = (id, fn) => { $(id).onclick = (e) => { const b = e.target.closest('button'); if (!b) return; [...$(id).children].forEach((x) => x.classList.toggle('is-on', x === b)); fn(b.dataset.v); }; };
seg('mtFormat', (v) => { mt.tall = v === 'hoch'; $('mtTitleRow').hidden = !mt.tall; $('mtHeight').hidden = mt.tall; });
seg('mtHeight', (v) => { mt.height = +v; });
for (const id of ['mtMusicVol', 'mtGameVol']) { const f = () => { $(id).nextElementSibling.textContent = `${$(id).value} %`; }; $(id).oninput = f; f(); }
$('mtGo').onclick = guard(async () => {
  $('mtGo').hidden = true; $('mtProg').hidden = false;
  try {
    const path = await call('make_montage', { job: { clips: picks, music: mt.music, tall: mt.tall, height: mt.height, title: $('mtTitle').value, music_vol: $('mtMusicVol').value / 100, game_vol: $('mtGameVol').value / 100 } });
    await load();
    const it = items.find((i) => i.path === path);
    if (it) openViewer(it);
  } finally { $('mtGo').hidden = false; $('mtProg').hidden = true; }
});
$('mtCancel').onclick = () => call('cancel_montage');
on('montage', (p) => { $('mtProg').querySelector('i').style.width = `${p.value * 100}%`; $('mtProg').querySelector('span').textContent = p.text; });

// --- Einstellungen ---
const COLORS = [['Aus', ''], ['Weiß', '#ffffff'], ['Rot', '#ff2b3d'], ['Grün', '#2bff66'], ['Blau', '#2f8bff'], ['Gelb', '#ffe62b'], ['Orange', '#ff9320'], ['Pink', '#ff5cc0'], ['Türkis', '#22f0ff'], ['Lila', '#c300ff']];
const refreshInfo = guard(async () => { info = await call('overview'); cfg = info.config; drawKeys(); });
function drawKeys() {
  const k = (s) => s.replace('Control', 'Strg').replace('Ctrl', 'Strg').replace('Shift', 'Umschalt').replace('Insert', 'Einfg');
  $('kClip').textContent = k(cfg.key_clip); $('kRecord').textContent = k(cfg.key_record); $('kShot').textContent = k(cfg.key_shot);
  return k;
}
const save = guard(async (patch) => {
  Object.assign(cfg, patch);
  info.keys_failed = await call('set_config', { config: cfg });
  drawKeys(); drawSettings(); refreshStatus();
});
function opt(label, hint, field) { const o = el('div', 'opt'), s = el('span', '', label); if (hint) s.append(el('small', '', hint)); o.append(s, field); return o; }
function sel(value, list, fn) {
  const s = el('select');
  list.forEach(([v, name]) => { const o = el('option', '', name); o.value = v; s.append(o); });
  s.value = String(value);
  s.onchange = () => fn(s.value);
  return s;
}
function sw(value, fn) { const s = el('input', 'sw'); s.type = 'checkbox'; s.checked = value; s.onchange = () => fn(s.checked); return s; }
function range(value, max, fn) {
  const r = el('label', 'zc-range'), i = el('input'), b = el('b', '', `${Math.round(value * 100)} %`);
  r.style.gridTemplateColumns = '1fr 48px';
  i.type = 'range'; i.min = 0; i.max = max; i.value = value * 100;
  i.oninput = () => { b.textContent = `${i.value} %`; };
  i.onchange = () => fn(i.value / 100);
  r.append(i, b);
  return r;
}
let waitKey = null;
function keyField(name) {
  const b = el('button', 'val', drawKeys()(cfg[name]) || 'Keine');
  if (info.keys_failed.includes(cfg[name])) { b.classList.add('is-bad'); b.title = 'Diese Taste ist schon von einem anderen Programm belegt'; b.append(icon('fa-triangle-exclamation')); }
  b.onclick = () => { waitKey = name; document.querySelectorAll('.is-wait').forEach((x) => x.classList.remove('is-wait')); b.classList.add('is-wait'); b.textContent = 'Taste drücken'; };
  return b;
}
function dirField(name) {
  const b = el('button', 'val', cfg[name]);
  b.title = cfg[name];
  b.onclick = guard(async () => { const p = await T.dialog.open({ directory: true, defaultPath: cfg[name] }); if (p) { await save({ [name]: p }); load(); } });
  return b;
}
const SPOTS = ['Oben links', 'Oben Mitte', 'Oben rechts', 'Links', 'Mitte', 'Rechts', 'Unten links', 'Unten Mitte', 'Unten rechts'];
function spot(value, fn) {
  const g = el('div', 'spot');
  SPOTS.forEach((name, i) => { const b = el('button', i === value ? 'is-on' : ''); b.title = name; b.setAttribute('aria-label', name); b.onclick = () => fn(i); g.append(b); });
  return g;
}
function lookSvg(l) {
  const NS = 'http://www.w3.org/2000/svg', svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '-30 -30 60 60');
  const rects = (form, len, gap, t) => { const a = -t / 2, b = t / 2; return form === 'plus' ? [[a - len, a, len * 2 + t, t], [a, a - len, t, len * 2 + t]] : [[a - gap - len, a, len, t], [b + gap, a, len, t], [a, a - gap - len, t, len], [a, b + gap, t, len]]; };
  const draw = (form, color, len, gap, t) => {
    const g = document.createElementNS(NS, 'g');
    if (form === 'x') g.setAttribute('transform', 'rotate(45)');
    for (const [x, y, w, h] of rects(form, len, gap, t)) {
      const r = document.createElementNS(NS, 'rect');
      Object.entries({ x, y, width: w, height: h, fill: color, stroke: 'rgba(0,0,0,.85)', 'stroke-width': 1, 'paint-order': 'stroke' }).forEach(([k, v]) => r.setAttribute(k, v));
      g.append(r);
    }
    svg.append(g);
  };
  const f = [0.75, 1, 1.5][l.kill_size], kc = COLORS[l.kill_color][1], cc = COLORS[l.cross_color][1];
  if (cc) draw(['kreuz', 'x', 'plus'][l.cross_form], cc, 7, 4, 2);
  if (kc && l.kill_form === 0) { const c = document.createElementNS(NS, 'circle'); Object.entries({ r: 5 * f, fill: kc, stroke: 'rgba(0,0,0,.85)', 'stroke-width': 1.5 }).forEach(([k, v]) => c.setAttribute(k, v)); svg.append(c); }
  else if (kc) draw(['', 'kreuz', 'x', 'plus'][l.kill_form], kc, 8 * f, 4 * f, 2.5 * f);
  return svg;
}
function box(name, ...rows) { const b = el('div', 'box'); b.append(el('h2', 'zc-sec', name), ...rows); return b; }
function drawSettings() {
  if (waitKey) return;
  const c = cfg, num = (k) => (v) => save({ [k]: +v }), flag = (k) => (v) => save({ [k]: v }), look = (k) => (v) => save({ look: { ...cfg.look, [k]: +v } });
  const mon = info.monitors[c.monitor] || info.monitors[0] || { width: 0, height: 0 };
  const idx = (l) => l.map((x, i) => [i, Array.isArray(x) ? x[0] : x]);
  const cols = idx(COLORS), l = el('div', 'look'), lr = el('div');
  lr.append(
    opt('Killdot Form', '', sel(c.look.kill_form, idx(['Punkt', 'Kreuz', 'X', 'Plus']), look('kill_form'))),
    opt('Killdot Farbe', '', sel(c.look.kill_color, cols, look('kill_color'))),
    opt('Killdot Größe', '', sel(c.look.kill_size, idx(['Klein', 'Normal', 'Groß']), look('kill_size'))),
    opt('Crosshair Form', '', sel(c.look.cross_form, idx(['Kreuz', 'X', 'Plus']), look('cross_form'))),
    opt('Crosshair Farbe', '', sel(c.look.cross_color, cols, look('cross_color'))));
  l.append(lookSvg(c.look), lr);
  const acc = el('button', 'val', info.user ? 'Abmelden' : 'Mit Discord anmelden');
  acc.onclick = guard(async () => { if (info.user) { await call('logout'); info.user = null; } else await login(); drawSettings(); });
  $('set').replaceChildren(
    box('Aufnahme',
      opt('Puffer', 'Nimmt dauernd auf, gespeichert wird nur auf Taste oder Kill', sw(c.replay_on, flag('replay_on'))),
      opt('Nur wenn FiveM läuft', '', sw(c.only_fivem, flag('only_fivem'))),
      opt('Bildschirm', '', sel(c.monitor, info.monitors.map((m) => [m.index, `${m.index + 1} · ${m.width}×${m.height}`]), num('monitor'))),
      opt('Auflösung', mon.height < 1440 && c.height === 1440 ? 'Dein Bildschirm hat weniger, das Bild wird hochgerechnet' : '', sel(c.height, [[0, `Wie Bildschirm (${mon.height}p)`], [1080, '1080p'], [1440, '1440p (2K)']], num('height'))),
      opt('Bilder pro Sekunde', '', sel(c.fps, [[60, '60'], [30, '30']], num('fps'))),
      opt('Qualität', '', sel(c.quality, [[1, 'Klein'], [2, 'Normal'], [3, 'Hoch']], num('quality'))),
      opt('Mauszeiger zeigen', '', sw(c.cursor, flag('cursor')))),
    box('Clips',
      opt('Länge auf Taste', '', sel(c.replay_s, [[15, '15 s'], [30, '30 s'], [60, '1 min'], [120, '2 min'], [300, '5 min'], [600, '10 min']], num('replay_s'))),
      opt('Kills automatisch speichern', '', sw(c.auto_clip, flag('auto_clip'))),
      opt('Auch Tode speichern', '', sw(c.clip_deaths, flag('clip_deaths'))),
      opt('Vor dem Kill', '', sel(c.pre_s, [5, 10, 15, 20, 30].map((v) => [v, `${v} s`]), num('pre_s'))),
      opt('Nach dem Kill', '', sel(c.post_s, [3, 5, 10, 20].map((v) => [v, `${v} s`]), num('post_s'))),
      opt('Ordner', '', dirField('output')), opt('Musikordner', '', dirField('music_dir'))),
    box('Kill-Erkennung', l, el('p', 'hint', 'Stell hier dasselbe ein wie im Spiel unter Crosshair. Das rote X von GTA und die Kill-Meldung werden immer erkannt.')),
    box('Tasten', opt('Clip sichern', '', keyField('key_clip')), opt('Aufnahme starten und beenden', '', keyField('key_record')), opt('Bild machen', '', keyField('key_shot'))),
    box('Overlay im Spiel',
      opt('Overlay öffnen', 'Alles direkt im Spiel. Dafür muss GTA im randlosen Fenster laufen.', keyField('key_overlay')),
      opt('Platz', '', spot(c.overlay_pos, num('overlay_pos'))),
      opt('Größe', '', sel(c.overlay_size, [[80, 'Klein'], [100, 'Normal'], [120, 'Groß']], num('overlay_size'))),
      opt('Hintergrund abdunkeln', '', sw(c.overlay_dim, flag('overlay_dim'))),
      opt('Meldungen zeigen', 'Kill erkannt, Clip gespeichert', sw(c.toast, flag('toast'))),
      opt('Platz der Meldungen', '', spot(c.toast_pos, num('toast_pos'))),
      opt('Aufnahmepunkt zeigen', 'Roter Punkt mit Laufzeit', sw(c.badge, flag('badge'))),
      opt('Platz des Aufnahmepunkts', '', spot(c.badge_pos, num('badge_pos'))),
      el('p', 'hint', 'Einblendungen siehst nur du, in Clips und Bildern fehlen sie.')),
    box('Ton', opt('Spiel und PC', '', range(c.game_vol, 200, (v) => save({ game_vol: v }))), opt('Mikrofon aufnehmen', '', sw(c.mic_on, flag('mic_on'))), opt('Mikrofon', '', range(c.mic_vol, 300, (v) => save({ mic_vol: v })))),
    box('Teilen', opt('Discord-Grenze', 'So groß darf eine Datei bei dir sein', sel(c.discord_mb, [[10, '10 MB (ohne Nitro)'], [50, '50 MB (Nitro Basic)'], [500, '500 MB (Nitro)']], num('discord_mb'))), opt(info.user ? `Angemeldet als ${info.user}` : 'Nicht angemeldet', 'Nur für Links nötig', acc), opt('Links verkleinern', 'Spielt dann flüssig direkt im Chat', sw(c.share_small, flag('share_small'))), el('p', 'hint', `Zeno Clips ${info.version} · Encoder ${info.encoder.replace('h264_', '').toUpperCase()}`)));
}
const login = guard(async () => {
  try { info.user = await call('login'); say(`Angemeldet als ${info.user}`); } finally { $('login').hidden = true; $('loginCode').textContent = '····'; }
});
on('login-code', (c) => { $('loginCode').textContent = c; $('login').hidden = false; });
$('loginHide').onclick = () => { $('login').hidden = true; };

// --- Tasten ---
const NAMED = { Insert: 'Insert', Delete: 'Delete', Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown', Pause: 'Pause', PrintScreen: 'PrintScreen' };
addEventListener('keydown', (e) => {
  if (waitKey) {
    e.preventDefault();
    if (['Control', 'Alt', 'Shift', 'Meta', 'AltGraph'].includes(e.key)) return;
    const name = waitKey;
    waitKey = null;
    if (e.key === 'Escape') return drawSettings();
    if (e.key === 'Backspace') return save({ [name]: '' });
    const base = NAMED[e.code] || (/^F\d+$/.test(e.code) ? e.code : e.code.replace(/^Key|^Digit/, ''));
    const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift'].filter(Boolean);
    if (!mods.length && !NAMED[e.code] && !/^F\d+$/.test(e.code)) { say('Buchstaben brauchen Strg, Alt oder Umschalt dazu', true); return drawSettings(); }
    return save({ [name]: [...mods, base].join('+') });
  }
  if ($('viewer').hidden) return;
  const v = video();
  if (e.key === 'Escape') closeViewer();
  else if (v && e.target.tagName !== 'INPUT') {
    const step = { ArrowLeft: -2, ArrowRight: 2, ',': -1 / 30, '.': 1 / 30 }[e.key];
    if (e.key === ' ') { e.preventDefault(); playPause(); } else if (step) v.currentTime = Math.max(0, v.currentTime + step);
  }
});
addEventListener('contextmenu', (e) => { if (e.target.tagName !== 'INPUT') e.preventDefault(); });

// --- Fenster ---
const win = T.window.getCurrentWindow();
$('winMin').onclick = () => win.minimize();
$('winMax').onclick = () => win.toggleMaximize();
$('winClose').onclick = () => win.close();

on('status', refreshStatus);
on('library', load);
on('config', () => refreshInfo().then(() => { if ($('page-settings').classList.contains('is-on')) drawSettings(); }));
on('toast', (p) => { if (p.kind === 'err') say(p.text, true); });
refreshInfo().then(() => { refreshStatus(); load(); });

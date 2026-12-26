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

let cfg = null, info = null, items = [], filter = '', folder = null, picks = [], cur = null;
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
// „kill2_…“ im Namen zählt auch, wenn die Suche nichts findet: solche Clips sollen nie als leer gelten
const killsOf = (it) => it.meta.kills.length || it.hits;
const when = (it) => new Date(it.time * 1000);
const title = (it) => {
  const n = killsOf(it);
  if (it.kind === 'bild') return 'Bild';
  if (it.kind === 'montage') return 'Montage';
  if (it.kind === 'aufnahme') return 'Aufnahme';
  return n ? killText(n) : 'Clip';
};

// --- Seiten ---
const KINDS = [['', 'Alle', 'fa-photo-film'], ['kill', 'Kills', 'fa-crosshairs'], ['clip', 'Clips', 'fa-film'], ['aufnahme', 'Aufnahmen', 'fa-video'], ['bild', 'Bilder', 'fa-image'], ['montage', 'Montagen', 'fa-clapperboard']];
const isKind = (it, k) => !k || (k === 'kill' ? it.kind !== 'montage' && killsOf(it) > 0 : it.kind === k);
let page = 'clips';
function show(p) {
  page = p;
  if (p !== 'clips') paneVideo()?.pause();
  document.querySelectorAll('.page').forEach((x) => x.classList.toggle('is-on', x.id === `page-${p}`));
  drawNav();
  if (p === 'montage') { drawMontage(); drawMusic(); }
  if (p === 'clean') drawClean(true);
  if (p === 'settings') refreshInfo().then(drawSettings);
}
const SEP = ' › ', folded = new Set(JSON.parse(localStorage.folded || '[]'));
const inFolder = (i, d) => i.folder === d || i.folder.startsWith(d + SEP);
function fold(d) {
  if (!folded.delete(d)) folded.add(d);
  localStorage.folded = JSON.stringify([...folded]);
  drawNav();
}
$('foldDirs').onclick = () => fold('');
const binNote = (l) => l.reduce((n, i) => n + i.size, 0) > 40e9 ? '\n\nAchtung: So viel passt vielleicht nicht in den Papierkorb. Dann ist ein Teil endgültig weg.' : '';
const removeFolder = guard(async (d) => {
  const l = items.filter((i) => inFolder(i, d)), kills = l.filter((i) => killsOf(i) > 0).length;
  if (!l.length) return;
  const text = `Ordner „${d}“ löschen?\n\n${l.length} ${l.length === 1 ? 'Datei' : 'Dateien'} (${mb(l.reduce((n, i) => n + i.size, 0))}) ${l.length === 1 ? 'kommt' : 'kommen'} in den Papierkorb${kills ? `, davon ${kills} mit Kills` : ''}. Unterordner sind dabei.${binNote(l)}`;
  if (!await T.dialog.confirm(text, { title: 'KillReaper', kind: 'warning', okLabel: 'Ordner löschen', cancelLabel: 'Abbrechen' })) return;
  say('Wird gelöscht …');
  try { await call('delete_many', { paths: l.map((i) => i.path) }); say(`„${d}“ liegt im Papierkorb.`); } finally { await load(); }
});
function drawNav() {
  const item = (label, ic, n, on, fn) => {
    const b = el('button', on ? 'is-on' : '');
    b.append(icon(ic), el('span', '', label), el('em', '', n));
    b.title = label;
    b.onclick = () => { fn(); chosen.clear(); show('clips'); drawGrid(); $('grid').scrollTop = 0; chooseFirst(); };
    return b;
  };
  const lib = page === 'clips';
  $('navKinds').replaceChildren(...KINDS.map(([k, name, ic]) => item(name, ic, items.filter((i) => isKind(i, k)).length, lib && folder == null && filter === k, () => { filter = k; folder = null; })));
  const dirs = new Map();
  for (const i of items) {
    const parts = i.folder.split(SEP);
    parts.forEach((_, k) => { const d = parts.slice(0, k + 1).join(SEP); dirs.set(d, (dirs.get(d) || 0) + 1); });
  }
  const all = [...dirs.keys()].sort((a, b) => a.localeCompare(b, 'de'));
  $('foldDirs').setAttribute('aria-expanded', !folded.has(''));
  $('navDirs').replaceChildren(...folded.has('') ? [] : all.filter((d) => ![...folded].some((f) => d.startsWith(f + SEP))).map((d) => {
    const parts = d.split(SEP), row = el('div', 'dir');
    const b = item(parts.at(-1), 'fa-folder', dirs.get(d), lib && folder === d, () => { folder = d; filter = ''; });
    b.title = d;
    row.style.setProperty('--deep', parts.length - 1);
    row.append(b);
    if (all.some((x) => x.startsWith(d + SEP))) {
      const f = el('button', 'dir-fold');
      f.append(icon('fa-chevron-down'));
      f.title = f.ariaLabel = folded.has(d) ? 'Ausklappen' : 'Einklappen';
      f.setAttribute('aria-expanded', !folded.has(d));
      f.onclick = () => fold(d);
      row.append(f);
    }
    const x = el('button', 'dir-del');
    x.append(icon('fa-trash'));
    x.title = x.ariaLabel = `Ordner „${parts.at(-1)}“ löschen`;
    x.onclick = () => removeFolder(d);
    row.append(x);
    row.oncontextmenu = (e) => { e.preventDefault(); folderMenu(e.clientX, e.clientY, d); };
    return row;
  }));
  document.querySelectorAll('.side-foot button').forEach((b) => b.classList.toggle('is-on', b.dataset.page === page));
}
document.querySelector('.side-foot').onclick = (e) => { const b = e.target.closest('button'); if (b) show(b.dataset.page); };
const addFolder = guard(async () => {
  const p = await T.dialog.open({ directory: true });
  if (!p || p === cfg.output || cfg.folders.includes(p)) return;
  await save({ folders: [...cfg.folders, p] });
  await load();
});
$('addDir').onclick = addFolder;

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
  return diff === 0 ? 'Heute' : diff === 1 ? 'Gestern' : diff < 7 ? 'Letzte 7 Tage' : d.toLocaleDateString('de-DE', { month: 'long', year: 'numeric' });
}
const chosen = new Set(), nodes = new Map();
let shown = [], anchor = null;
let sort = localStorage.sort || 'time', view = localStorage.view || 'tiles';
const NAMES = { clip: 'Clip', aufnahme: 'Aufnahme', bild: 'Bild', montage: 'Montage' };

function wire(node, it) {
  node.tabIndex = 0;
  node.onclick = (e) => choose(it, e);
  node.ondblclick = () => openViewer(it);
  node.oncontextmenu = (e) => { e.preventDefault(); if (!chosen.has(it.path)) choose(it, {}); openMenu(e.clientX, e.clientY); };
  nodes.set(it.path, node);
  return node;
}
function card(it) {
  const c = el('div', 'card'), pic = el('div', 'pic'), m = it.meta, n = killsOf(it);
  pic.append(thumb(it.path));
  if (it.kind !== 'bild') {
    if (n) { const k = el('div', 'kills'); k.append(icon('fa-crosshairs'), String(n)); pic.append(k); }
    if (m.duration) {
      pic.append(el('div', 'len', clock(m.duration)));
      const s = el('div', 'strip');
      for (const k of m.kills) { const b = el('b'); b.style.left = `${k / m.duration * 100}%`; s.append(b); }
      pic.append(s);
    }
    const add = el('button', 'add');
    add.title = picks.includes(it.path) ? 'Aus der Montage nehmen' : 'Zur Montage';
    add.append(icon(picks.includes(it.path) ? 'fa-check' : 'fa-plus'));
    add.classList.toggle('is-on', picks.includes(it.path));
    add.onclick = (e) => { e.stopPropagation(); togglePick(it.path); };
    add.ondblclick = (e) => e.stopPropagation();
    if (it.kind !== 'montage') pic.append(add);
  }
  const cap = el('div', 'cap');
  if (m.share) cap.append(icon('fa-link'));
  cap.append(el('b', '', title(it)), el('span', '', when(it).toLocaleString('de-DE', { day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' }).replace(',', '')));
  c.append(pic, cap);
  c.title = it.name;
  return wire(c, it);
}
const COLS = [['name', 'Name'], ['', 'Typ'], ['kills', 'Kills'], ['', 'Länge'], ['size', 'Größe'], ['time', 'Datum'], ['', 'Ordner']];
function line(it) {
  const r = el('div', 'li');
  const n = killsOf(it), name = el('span');
  name.append(icon({ bild: 'fa-image', aufnahme: 'fa-video', montage: 'fa-clapperboard' }[it.kind] || 'fa-film'), it.name);
  name.title = it.name;
  r.append(name, el('span', '', NAMES[it.kind]), el('span', n ? 'is-kill' : '', it.kind === 'bild' ? '' : n || ''), el('span', '', it.meta.duration ? clock(it.meta.duration) : ''), el('span', '', mb(it.size)), el('span', '', when(it).toLocaleString('de-DE', { dateStyle: 'short', timeStyle: 'short' })), el('span', '', it.folder));
  return wire(r, it);
}
const ORDER = { time: (a, b) => b.time - a.time, old: (a, b) => a.time - b.time, kills: (a, b) => killsOf(b) - killsOf(a) || b.time - a.time, size: (a, b) => b.size - a.size, name: (a, b) => a.name.localeCompare(b.name, 'de', { numeric: true }) };
function drawGrid() {
  const q = $('search').value.trim().toLowerCase(), grid = $('grid'), top = grid.scrollTop;
  shown = items.filter((i) => (folder == null ? isKind(i, filter) : inFolder(i, folder))
    && (!q || `${i.name} ${title(i)} ${when(i).toLocaleDateString('de-DE')} ${i.folder}`.toLowerCase().includes(q))).sort(ORDER[sort]);
  for (const p of [...chosen]) if (!shown.some((i) => i.path === p)) chosen.delete(p);
  $('libName').textContent = folder ?? KINDS.find((k) => k[0] === filter)[1];
  $('libN').textContent = `${shown.length.toLocaleString('de-DE')} ${shown.length === 1 ? 'Datei' : 'Dateien'}, ${mb(shown.reduce((n, i) => n + i.size, 0))}`;
  nodes.clear();
  grid.replaceChildren();
  if (!shown.length) {
    const e = el('div', 'zc-empty');
    e.append(icon('fa-film'), items.length ? 'Nichts gefunden' : 'Noch keine Clips. Kills werden automatisch gespeichert.');
    grid.append(e);
  } else if (view === 'list') {
    const h = el('div', 'li is-head');
    COLS.forEach(([k, name]) => {
      const b = el('button', '', name);
      b.disabled = !k;
      if (k && (sort === k || (k === 'time' && sort === 'old'))) b.append(icon(sort === 'old' || sort === 'name' ? 'fa-chevron-up' : 'fa-chevron-down'));
      b.onclick = () => setSort(k === 'time' && sort === 'time' ? 'old' : k);
      h.append(b);
    });
    const box = el('div', 'lines');
    box.append(h, ...shown.map(line));
    grid.append(box);
  } else if (sort === 'time' || sort === 'old') {
    let day = '', box = null, head = null, n = 0;
    for (const it of shown) {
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
  } else {
    const box = el('div', 'cards');
    box.append(...shown.map(card));
    grid.append(box);
  }
  grid.scrollTop = top;
  drawChosen();
}

function drawChosen() {
  for (const [p, n] of nodes) n.classList.toggle('is-sel', chosen.has(p));
  drawPane();
}
function chooseFirst() {
  if (chosen.size || !shown.length) return;
  anchor = shown[0].path;
  chosen.add(anchor);
  drawChosen();
}

// --- Vorschau rechts ---
let paneKey = null;
function drawPane(force) {
  const l = selected(), key = l.map((i) => i.path).join('|'), box = $('pane');
  if (key === paneKey && !force) return;
  const same = key === paneKey, old = box.querySelector('video');
  paneKey = key;
  if (old && !same) { old.pause(); old.removeAttribute('src'); old.load(); }
  const btn = (ic, name, fn, cls = 'zc-btn') => { const b = el('button', cls); b.append(icon(ic), el('span', '', name)); b.onclick = fn; return b; };
  if (l.length !== 1) {
    const e = el('div', 'pane-multi');
    if (l.length) {
      const stack = el('div', 'stack');
      l.slice(0, 3).forEach((i) => stack.append(thumb(i.path)));
      e.append(stack, el('h2', '', `${l.length} ausgewählt`), el('p', '', mb(l.reduce((n, i) => n + i.size, 0))), btn('fa-scissors', 'Zur Montage', pickSelected, 'zc-cta'), btn('fa-trash', 'Löschen', removeSelected, 'zc-btn is-danger'));
    } else e.append(el('p', '', 'Klick einen Clip an, dann läuft er hier.'));
    box.replaceChildren(e);
    return;
  }
  const it = l[0], pic = it.kind === 'bild', m = it.meta, n = killsOf(it);
  let stage = same && box.querySelector('.pane-stage');
  if (!stage) {
    stage = el('div', 'pane-stage');
    if (pic) { const i = el('img'); i.alt = ''; i.src = src(it.path); stage.append(i); }
    else {
      const v = el('video');
      v.src = src(it.path); v.muted = true; v.loop = true; v.playsInline = true;
      const go = el('button', 'pane-play'); go.append(icon('fa-play')); go.title = 'Abspielen';
      v.onplay = v.onpause = () => { go.hidden = !v.paused; };
      v.onclick = () => v.pause();
      go.onclick = () => v.play();
      v.ontimeupdate = () => { const p = box.querySelector('.pane-pos'); if (p && v.duration) p.style.left = `${v.currentTime / v.duration * 100}%`; };
      v.ondblclick = () => openViewer(it);
      stage.append(v, go);
    }
  }
  const parts = [stage];
  if (!pic) {
    const bar = el('div', 'pane-bar');
    for (const k of m.duration ? m.kills : []) { const b = el('b'); b.style.left = `${k / m.duration * 100}%`; bar.append(b); }
    bar.append(el('i', 'pane-pos'));
    bar.onpointerdown = (e) => { const v = stage.querySelector('video'), r = bar.getBoundingClientRect(); if (v.duration) v.currentTime = (e.clientX - r.left) / r.width * v.duration; };
    parts.push(bar);
  }
  const facts = el('dl');
  const fact = (a, b) => { if (b) facts.append(el('dt', '', a), el('dd', '', b)); };
  fact('Aufgenommen', when(it).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' }));
  if (!pic) fact('Länge', m.duration ? clock(m.duration) : '…');
  if (m.width) fact('Auflösung', `${m.width}×${m.height}`);
  fact('Größe', mb(it.size));
  fact('Ordner', it.folder);
  const name = el('p', 'pane-name', it.name); name.title = it.name;
  const acts = el('div', 'pane-acts');
  const link = btn('fa-link', it.meta.share ? 'Link kopieren' : 'Hochladen und Link kopieren', () => shareLink(it));
  link.id = 'paneLink'; link.disabled = sharing.has(it.path);
  acts.append(btn('fa-copy', 'Für Discord kopieren', () => copyFile(it), 'zc-cta'), link, btn(pic ? 'fa-expand' : 'fa-crop-simple', pic ? 'Groß ansehen' : 'Öffnen und schneiden', () => openViewer(it)));
  if (!pic && it.kind !== 'montage') acts.append(btn(picks.includes(it.path) ? 'fa-check' : 'fa-scissors', picks.includes(it.path) ? 'In der Montage' : 'Zur Montage', () => togglePick(it.path)));
  const small = el('div', 'pane-two');
  small.append(btn('fa-folder-open', 'Im Explorer', guard(() => call('reveal', { path: it.path }))), btn('fa-trash', 'Löschen', removeSelected, 'zc-btn is-danger'));
  acts.append(small);
  const body = el('div', 'pane-body');
  body.append(el('h2', n ? 'has-kills' : '', title(it)), name, facts, acts);
  parts.push(body);
  if (same) { [...box.children].forEach((c) => c !== stage && c.remove()); box.append(...parts.slice(1)); } else box.replaceChildren(...parts);
  if (!pic && !m.duration) call('details', { path: it.path }).then((d) => { it.meta = d; if (paneKey === it.path) drawPane(true); }).catch(() => {});
}
// Kill-Stellen erst suchen, wenn man kurz bei dem Clip bleibt, und immer nur eine Suche zugleich
let markTimer = 0, marking = false;
function markLater(it) {
  clearTimeout(markTimer);
  markTimer = setTimeout(async () => {
    if (paneKey !== it.path || it.kind !== 'clip' || it.meta.scanned || !(it.meta.duration < 180)) return;
    if (marking) { markLater(it); return; }
    marking = true;
    try { it.meta = { ...it.meta, ...await call('find_kills', { path: it.path }) }; } catch { return; } finally { marking = false; }
    if (paneKey === it.path) drawPane(true);
    const n = nodes.get(it.path);
    if (n && view === 'tiles') { const c = card(it); c.classList.toggle('is-sel', chosen.has(it.path)); n.replaceWith(c); }
  }, 900);
}
const paneVideo = () => $('pane').querySelector('video');
document.addEventListener('visibilitychange', () => { if (document.hidden) paneVideo()?.pause(); });

// --- Auswahl wie im Explorer: Klick, Strg, Umschalt ---
function choose(it, e) {
  if (e.shiftKey && anchor) {
    const [a, b] = [shown.findIndex((i) => i.path === anchor), shown.indexOf(it)].sort((x, y) => x - y);
    if (!e.ctrlKey) chosen.clear();
    shown.slice(Math.max(0, a), b + 1).forEach((i) => chosen.add(i.path));
  } else {
    if (e.ctrlKey) chosen.has(it.path) ? chosen.delete(it.path) : chosen.add(it.path);
    else { chosen.clear(); chosen.add(it.path); }
    anchor = it.path;
  }
  nodes.get(it.path)?.focus({ preventScroll: true });
  drawChosen();
  if (chosen.size === 1) { paneVideo()?.play().catch(() => {}); markLater(it); }
}
const selected = () => shown.filter((i) => chosen.has(i.path));
const copyFile = guard(async (it) => { say('Wird vorbereitet …'); await call('copy_file', { path: it.path }); say('Kopiert. In Discord Strg+V drücken.'); });
const removeSelected = guard(async () => {
  const l = selected();
  if (!l.length) return;
  if (!await T.dialog.confirm(l.length === 1 ? `„${l[0].name}“ in den Papierkorb verschieben?` : `${l.length} Dateien in den Papierkorb verschieben?`, { title: 'KillReaper', kind: 'warning', okLabel: 'Löschen', cancelLabel: 'Abbrechen' })) return;
  try { for (const it of l) await call('delete', { path: it.path }); } finally { await load(); }
});
function pickSelected() {
  picks.push(...selected().filter((i) => i.kind !== 'bild' && i.kind !== 'montage' && !picks.includes(i.path)).map((i) => i.path));
  drawPicks(); drawGrid(); drawPane(true);
}

const addMenu = (ic, name, key, fn, cls = '') => { const b = el('button', cls); b.append(icon(ic), el('span', '', name), el('em', '', key)); b.onclick = () => { closeMenu(); fn(); }; $('menu').append(b); };
function placeMenu(x, y) {
  const m = $('menu');
  m.hidden = false;
  m.style.left = `${Math.min(x, innerWidth - m.offsetWidth - 8)}px`;
  m.style.top = `${Math.min(y, innerHeight - m.offsetHeight - 8)}px`;
}
function folderMenu(x, y, d) {
  $('menu').replaceChildren();
  addMenu('fa-folder-open', 'Im Explorer zeigen', '', guard(() => call('reveal', { path: items.find((i) => inFolder(i, d)).path })));
  addMenu('fa-trash', 'Ordner löschen', '', () => removeFolder(d), 'is-danger');
  placeMenu(x, y);
}
function openMenu(x, y) {
  const l = selected(), one = l.length === 1 ? l[0] : null, m = $('menu'), add = addMenu;
  m.replaceChildren();
  if (one) {
    add('fa-play', 'Öffnen', 'Enter', () => openViewer(one));
    add('fa-copy', 'Für Discord kopieren', 'Strg+C', () => copyFile(one));
    add('fa-link', one.meta.share ? 'Link kopieren' : 'Hochladen und Link kopieren', '', () => shareLink(one));
    add('fa-folder-open', 'Im Explorer zeigen', '', guard(() => call('reveal', { path: one.path })));
    m.append(el('hr'));
  }
  if (l.some((i) => i.kind !== 'bild' && i.kind !== 'montage')) add('fa-scissors', 'Zur Montage', '', pickSelected);
  add('fa-trash', 'Löschen', 'Entf', removeSelected, 'is-danger');
  placeMenu(x, y);
}
function closeMenu() { $('menu').hidden = true; }
addEventListener('pointerdown', (e) => { if (!e.target.closest('#menu')) closeMenu(); });
addEventListener('blur', closeMenu);
$('grid').addEventListener('scroll', closeMenu);
$('grid').addEventListener('click', (e) => { if (!e.target.closest('.card,.li')) { chosen.clear(); drawChosen(); } });

function step(e) {
  const at = shown.findIndex((i) => i.path === anchor);
  let to = at;
  if (at < 0) to = 0;
  else if (view === 'list') to += { ArrowUp: -1, ArrowDown: 1 }[e.key] || 0;
  else if (e.key === 'ArrowLeft') to--;
  else if (e.key === 'ArrowRight') to++;
  else {
    const a = nodes.get(anchor).getBoundingClientRect(), d = e.key === 'ArrowDown' ? 1 : -1;
    let row = null;
    for (let i = at + d; shown[i]; i += d) {
      const b = nodes.get(shown[i].path).getBoundingClientRect();
      if ((b.top - a.top) * d < 4) continue;
      row ??= b.top;
      if (Math.abs(b.top - row) > 4) break;
      if (to === at || Math.abs(b.left - a.left) < Math.abs(nodes.get(shown[to].path).getBoundingClientRect().left - a.left)) to = i;
    }
  }
  const it = shown[to];
  if (!it) return;
  choose(it, {});
  nodes.get(it.path).scrollIntoView({ block: 'nearest' });
}
addEventListener('keydown', (e) => {
  if (!$('menu').hidden && e.key === 'Escape') { closeMenu(); return; }
  if (page !== 'clips' || cur || !$('login').hidden) return;
  if (e.ctrlKey && e.key === 'f') { e.preventDefault(); $('search').focus(); return; }
  if (e.key === 'F5') { e.preventDefault(); load(); return; }
  if (['INPUT', 'SELECT'].includes(e.target.tagName)) return;
  const l = selected();
  if (e.ctrlKey && e.key === 'a') { e.preventDefault(); shown.forEach((i) => chosen.add(i.path)); drawChosen(); }
  else if (e.ctrlKey && e.key === 'c' && l.length === 1) copyFile(l[0]);
  else if (e.key === 'Delete') removeSelected();
  else if (e.key === 'Enter' && l.length === 1 && e.target.tagName !== 'BUTTON') { e.preventDefault(); openViewer(l[0]); }
  else if (e.key === 'Escape') { chosen.clear(); drawChosen(); }
  else if (e.key.startsWith('Arrow') && shown.length) { e.preventDefault(); step(e); }
});

const load = guard(async () => {
  items = await call('list');
  picks = picks.filter((p) => items.some((i) => i.path === p));
  if (folder != null && !items.some((i) => inFolder(i, folder))) folder = null;
  drawNav(); drawGrid(); drawPicks(); chooseFirst(); drawPane(true);
  if (page === 'montage') drawMontage();
  if (page === 'clean' && !cl.busy) drawClean();
});
function setSort(v) { sort = localStorage.sort = v; $('sort').value = v; drawGrid(); }
function setView(v) { view = localStorage.view = v; [...$('view').children].forEach((x) => x.classList.toggle('is-on', x.dataset.v === v)); drawGrid(); }
$('sort').value = sort;
$('sort').onchange = () => setSort($('sort').value);
$('view').onclick = (e) => { const b = e.target.closest('button'); if (b) setView(b.dataset.v); };
[...$('view').children].forEach((x) => x.classList.toggle('is-on', x.dataset.v === view));
$('search').oninput = drawGrid;
$('openDir').onclick = guard(() => call('reveal', { path: selected()[0]?.path ?? (folder != null ? shown[0]?.path : null) ?? null }));
$('doClip').onclick = guard(() => call('clip_now'));
$('doShot').onclick = guard(() => call('screenshot'));
$('doRecord').onclick = guard(() => call('toggle_record'));

// --- Status ---
let st = null;
const refreshStatus = guard(async () => {
  st = await call('status');
  const rec = st.recording != null, l = $('live');
  l.className = `zc-live ${rec ? 'is-rec' : st.buffer ? 'is-on' : ''}`;
  l.lastElementChild.textContent = rec ? `Aufnahme ${clock(st.recording)}` : st.buffer ? `Puffer läuft, ${st.width}×${st.height}` : st.waiting ? 'Wartet auf FiveM' : cfg && !cfg.replay_on ? 'Puffer aus' : 'Startet';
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
  $('vwInfo').textContent = [cur.meta.width ? `${cur.meta.width}×${cur.meta.height}` : '', cur.kind === 'bild' ? '' : killText(killsOf(cur)), mb(cur.size), when(cur).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' })].filter(Boolean).join(' · ');
}
async function saveKills(kills) {
  await call('set_kills', { path: cur.path, kills });
  cur.meta.kills = kills.sort((a, b) => a - b);
  cur.meta.scanned = true;
  drawMarks(); drawGrid();
}
function drawShare() {
  $('vwShare').querySelector('span').textContent = cur.meta.share ? 'Link kopieren' : 'Hochladen und Link kopieren';
  $('vwUnshare').hidden = !cur.meta.share;
}
const openViewer = guard(async (it) => {
  paneVideo()?.pause();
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
  // Alte Clips kennen ihre Kill-Stellen noch nicht
  if (it.kind === 'clip' && !it.meta.scanned && it.meta.duration < 180) findKills(it).catch(() => {});
});
function closeViewer() {
  const v = video();
  if (v) { v.pause(); v.removeAttribute('src'); v.load(); }
  $('vwStage').replaceChildren();
  $('viewer').hidden = true;
  cur = null;
  drawPane(true);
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
const sharing = new Set();
const shareLink = guard(async (it) => {
  if (sharing.has(it.path)) return;
  if (!it.meta.share) {
    if (!info.user) { await login(); if (!info.user) return; }
    sharing.add(it.path); drawPane(true); $('vwShare').disabled = cur === it;
    try { it.meta.share = await call('upload', { path: it.path, title: title(it) }); } finally { sharing.delete(it.path); $('vwShare').disabled = false; if (cur === it) drawShare(); drawPane(true); }
    drawGrid();
  }
  await call('copy_text', { text: it.meta.share.url });
  say('Link kopiert. Einfach in Discord einfügen.');
});
$('vwShare').onclick = () => shareLink(cur);
$('vwUnshare').onclick = guard(async () => { const it = cur; await call('unshare', { path: it.path }); it.meta.share = null; if (cur === it) drawShare(); drawGrid(); say('Link gelöscht'); });
$('vwCopy').onclick = guard(async () => { await call('copy_image', { path: cur.path }); say('Bild kopiert'); });
$('vwTrim').onclick = guard(async () => {
  $('vwTrim').disabled = true;
  await call('trim', { path: cur.path, from: live.from, to: live.to });
  say('Ausschnitt gespeichert');
  await load();
});
$('vwMark').onclick = guard(() => saveKills([...cur.meta.kills, Math.round(video().currentTime * 1000) / 1000]));
async function findKills(it) {
  $('vwScan').disabled = true;
  try { it.meta = { ...it.meta, ...await call('find_kills', { path: it.path }) }; } finally { $('vwScan').disabled = false; }
  if (cur === it) drawMarks();
  drawGrid();
}
$('vwScan').onclick = guard(async () => { const it = cur; await findKills(it); say(`${killText(it.meta.kills.length)} gefunden`); });
$('vwDir').onclick = guard(() => call('reveal', { path: cur.path }));
$('vwDel').onclick = guard(async () => { const p = cur.path; closeViewer(); await call('delete', { path: p }); say('In den Papierkorb verschoben'); await load(); });
on('upload', (p) => {
  const t = `${p.text} ${p.value > 0 && p.value < 1 ? `${Math.round(p.value * 100)} %` : '…'}`;
  if (cur && cur.path === p.path) $('vwShare').querySelector('span').textContent = t;
  if (paneKey === p.path && $('paneLink')) $('paneLink').querySelector('span').textContent = t;
});

// --- Montage ---
const mt = { tall: false, height: 1080, music: null, own: [] };
function togglePick(path) {
  picks = picks.includes(path) ? picks.filter((p) => p !== path) : [...picks, path];
  drawPicks(); drawGrid(); drawPane(true);
}
function drawPicks() { $('pickCount').hidden = !picks.length; $('pickCount').textContent = picks.length; }
function drawMontage() {
  const box = $('mtList');
  box.replaceChildren();
  const list = picks.map((p) => items.find((i) => i.path === p)).filter(Boolean);
  const kills = list.reduce((n, i) => n + killsOf(i), 0);
  $('mtInfo').textContent = list.length ? `${list.length} Clips · ${killText(kills)}` : '';
  $('mtGo').disabled = !list.length;
  if (!list.length) {
    const e = el('div', 'zc-empty');
    e.append(icon('fa-scissors'), 'Noch leer. Clips auswählen und auf „Zur Montage“ klicken.');
    box.append(e);
    return;
  }
  list.forEach((it, n) => {
    const r = el('div', 'row'), t = el('div', 'grow');
    t.append(el('b', '', title(it)), el('small', '', `${when(it).toLocaleString('de-DE', { dateStyle: 'short', timeStyle: 'short' })} · ${it.meta.scanned || killsOf(it) ? killText(killsOf(it)) : 'Kills werden beim Erstellen gesucht'}`));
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

// --- Aufräumen ---
const cl = { tab: 'old', days: 30, kind: '', kills: '', check: true, on: new Set(), twins: null, busy: false, stop: false };
const byPath = () => new Map(items.map((i) => [i.path, i]));
function cleanGroups() {
  if (cl.tab === 'old') {
    const limit = Date.now() / 1000 - cl.days * 86400;
    const l = items.filter((i) => i.time < limit && isKind(i, cl.kind) && (cl.kills === '' || (cl.kills === 'none' ? !killsOf(i) : killsOf(i) > 0))).sort((a, b) => a.time - b.time);
    return l.length ? [{ list: l }] : [];
  }
  const map = byPath();
  return (cl.twins || []).map((t) => ({ exact: t.exact, list: t.paths.map((p) => map.get(p)).filter(Boolean) })).filter((g) => g.list.length > 1);
}
const cleanItems = () => cleanGroups().flatMap((g) => cl.tab === 'twins' ? g.list.slice(1) : g.list);
function drawClean(fresh) {
  if (fresh) cl.on.clear();
  const o = $('clOpts'), box = $('clList'), groups = cleanGroups();
  const lab = (t, f) => { const l = el('label', 'cl-opt'); l.append(el('span', '', t), f); return l; };
  const set = (k) => (v) => { cl[k] = k === 'days' ? +v : v; drawClean(true); };
  if (cl.tab === 'old') {
    const ck = sw(cl.check, (v) => { cl.check = v; });
    o.replaceChildren(
      lab('Älter als', sel(cl.days, [[7, '7 Tage'], [14, '2 Wochen'], [30, '1 Monat'], [60, '2 Monate'], [90, '3 Monate'], [0, 'Egal']], set('days'))),
      lab('Was', sel(cl.kind, [['', 'Alles'], ['clip', 'Clips'], ['aufnahme', 'Aufnahmen'], ['bild', 'Bilder'], ['montage', 'Montagen']], set('kind'))),
      lab('Kills', sel(cl.kills, [['', 'Egal'], ['none', 'Ohne Kills'], ['some', 'Mit Kills']], set('kills'))),
      lab('Vor dem Löschen auf Kills prüfen und Treffer behalten', ck));
  } else {
    const b = el('button', 'zc-btn'); b.append(icon('fa-magnifying-glass'), el('span', '', cl.twins ? 'Nochmal suchen' : 'Duplikate suchen')); b.onclick = findTwins;
    o.replaceChildren(b, el('p', 'hint', 'Findet gleiche Dateien und denselben Moment, der zweimal gespeichert wurde. Der oberste Clip jeder Gruppe bleibt.'));
  }
  const rows = [];
  for (const g of groups) {
    const wrap = el('div', cl.tab === 'twins' ? 'cl-group' : '');
    if (cl.tab === 'twins') wrap.append(el('h2', 'zc-sec', g.exact ? 'Gleiche Datei' : 'Gleicher Moment'));
    g.list.forEach((it, n) => {
      const keep = cl.tab === 'twins' && n === 0, row = el('label', 'cl-row'), c = el('input'), t = el('div', 'grow'), k = killsOf(it);
      c.type = 'checkbox'; c.checked = cl.on.has(it.path); c.disabled = keep || cl.busy;
      c.onchange = () => { c.checked ? cl.on.add(it.path) : cl.on.delete(it.path); sumClean(); };
      t.append(el('b', '', it.name), el('small', '', `${it.folder}, ${when(it).toLocaleString('de-DE', { dateStyle: 'medium', timeStyle: 'short' })}`));
      const state = keep ? 'Bleibt' : it.kind === 'bild' || it.kind === 'montage' ? '' : k ? killText(k) : it.meta.scanned ? 'Keine Kills' : 'Nicht geprüft';
      const look = el('button', 'zc-btn is-icon'); look.title = 'Ansehen'; look.append(icon('fa-play')); look.onclick = (e) => { e.preventDefault(); openViewer(it); };
      row.append(c, thumb(it.path), t, el('span', `cl-state${k && !keep ? ' is-kill' : ''}${keep ? ' is-keep' : ''}`, state), el('span', 'cl-size', mb(it.size)), look);
      wrap.append(row);
    });
    rows.push(wrap);
  }
  if (!rows.length) {
    const e = el('div', 'zc-empty');
    e.append(cl.tab === 'old' ? 'Dazu gibt es keine Dateien.' : cl.twins ? 'Keine Duplikate gefunden.' : 'Starte oben die Suche.');
    rows.push(e);
  }
  const top = box.scrollTop;
  box.replaceChildren(...rows);
  box.scrollTop = fresh ? 0 : top;
  sumClean();
}
function sumClean() {
  const all = cleanItems(), l = all.filter((i) => cl.on.has(i.path));
  $('clAll').checked = l.length > 0 && l.length === all.length;
  $('clAll').indeterminate = l.length > 0 && l.length < all.length;
  $('clAll').disabled = !all.length || cl.busy;
  $('clSum').textContent = `${l.length} von ${all.length}${l.length ? `, ${mb(l.reduce((n, i) => n + i.size, 0))}` : ''}`;
  $('clDel').disabled = !l.length || cl.busy;
}
function cleanBusy(on) {
  cl.busy = on; cl.stop = false;
  $('clProg').hidden = !on; $('clDel').hidden = on;
  cleanStep('', 0);
  drawClean();
}
function cleanStep(t, v) { $('clProg').querySelector('span').textContent = t; $('clProg').querySelector('i').style.width = `${v * 100}%`; }
$('clAll').onchange = () => { cl.on = new Set($('clAll').checked ? cleanItems().map((i) => i.path) : []); drawClean(); };
$('clTab').onclick = (e) => { const b = e.target.closest('button'); if (!b || cl.busy) return; cl.tab = b.dataset.v; [...$('clTab').children].forEach((x) => x.classList.toggle('is-on', x === b)); drawClean(true); };
$('clStop').onclick = () => { cl.stop = true; call('stop_twins'); };
on('twins', (v) => cleanStep('Suche Duplikate', v));
const findTwins = guard(async () => {
  if (cl.busy) return;
  cleanBusy(true);
  try { cl.twins = await call('find_twins'); cl.on = new Set(cl.twins.flatMap((t) => t.paths.slice(1))); } finally { cleanBusy(false); }
});
$('clDel').onclick = guard(async () => {
  let l = cleanItems().filter((i) => cl.on.has(i.path)), kept = 0, failed = 0;
  if (cl.tab === 'old' && cl.check) {
    cleanBusy(true);
    try {
      const open = l.filter((i) => !killsOf(i) && !i.meta.scanned && i.kind !== 'bild' && i.kind !== 'montage');
      for (const [n, it] of open.entries()) {
        if (cl.stop) return;
        cleanStep(`Prüfe auf Kills, ${n + 1} von ${open.length}`, n / open.length);
        // Was sich nicht prüfen lässt, bleibt liegen
        try { it.meta = { ...it.meta, ...await call('find_kills', { path: it.path }) }; } catch { failed++; cl.on.delete(it.path); }
      }
      if (cl.stop) return;
      for (const it of l) if (killsOf(it) && it.kind !== 'montage' && cl.on.delete(it.path)) kept++;
      l = l.filter((i) => cl.on.has(i.path));
    } finally { cleanBusy(false); }
  }
  const note = [kept ? `${kept} mit Kills ${kept === 1 ? 'bleibt' : 'bleiben'}.` : '', failed ? `${failed} nicht prüfbar, ${failed === 1 ? 'bleibt' : 'bleiben'} auch.` : ''].filter(Boolean).join(' ');
  if (!l.length) { say(`Nichts zu löschen. ${note}`); return; }
  if (!await T.dialog.confirm(`${l.length} ${l.length === 1 ? 'Datei' : 'Dateien'} (${mb(l.reduce((n, i) => n + i.size, 0))}) in den Papierkorb verschieben?${binNote(l)}${note ? `\n\n${note}` : ''}\n\nDer Platz wird erst frei, wenn du den Papierkorb leerst.`, { title: 'KillReaper', kind: 'warning', okLabel: 'Löschen', cancelLabel: 'Abbrechen' })) return;
  cleanBusy(true);
  let done = 0;
  try {
    for (const it of l) {
      if (cl.stop) break;
      cleanStep(`Lösche ${done + 1} von ${l.length}`, done / l.length);
      await call('delete', { path: it.path });
      cl.on.delete(it.path); done++;
    }
  } finally { cleanBusy(false); await load(); }
  say(`${done} ${done === 1 ? 'Datei' : 'Dateien'} gelöscht`);
});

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
function folderRow(p) {
  const b = el('button', 'zc-btn', 'Entfernen');
  b.title = 'Nur aus der Bibliothek nehmen, die Dateien bleiben';
  b.onclick = guard(async () => { await save({ folders: cfg.folders.filter((x) => x !== p) }); await load(); });
  return opt(p, '', b);
}
function folderAdd() {
  const b = el('button', 'zc-btn');
  b.append(icon('fa-plus'), el('span', '', 'Ordner hinzufügen'));
  b.onclick = addFolder;
  return b;
}
function box(name, ...rows) { const b = el('div', 'box'); b.append(el('h2', 'zc-sec', name), ...rows); return b; }
function drawSettings() {
  if (waitKey) return;
  const c = cfg, num = (k) => (v) => save({ [k]: +v }), flag = (k) => (v) => save({ [k]: v }), look = (k) => (v) => save({ look: { ...cfg.look, [k]: +v } });
  const mon = info.monitors[c.monitor] || info.monitors[0] || { width: 0, height: 0 };
  const idx = (l) => l.map((x, i) => [i, Array.isArray(x) ? x[0] : x]);
  const cols = [[0, 'Egal'], ...idx(COLORS).slice(1)], cross = idx(COLORS);
  const acc = el('button', 'val', info.user ? 'Abmelden' : 'Mit Discord anmelden');
  acc.onclick = guard(async () => { if (info.user) { await call('logout'); info.user = null; } else await login(); drawSettings(); });
  $('set').replaceChildren(
    box('Aufnahme',
      opt('Puffer', 'Nimmt dauernd auf, gespeichert wird nur auf Taste oder Kill', sw(c.replay_on, flag('replay_on'))),
      opt('Nur wenn FiveM läuft', '', sw(c.only_fivem, flag('only_fivem'))),
      opt('Bildschirm', '', sel(c.monitor, info.monitors.map((m) => [m.index, `${m.index + 1} · ${m.width}×${m.height}`]), num('monitor'))),
      opt('Auflösung', mon.height < 1440 && c.height === 1440 ? 'Dein Bildschirm hat weniger, das Bild wird hochgerechnet' : '', sel(c.height, [[0, `Wie Bildschirm (${mon.height}p)`], [720, '720p'], [1080, '1080p'], [1440, '1440p (2K)']], num('height'))),
      opt('Bilder pro Sekunde', '', sel(c.fps, [[60, '60'], [30, '30']], num('fps'))),
      opt('Qualität', '', sel(c.quality, [[1, 'Klein'], [2, 'Normal'], [3, 'Hoch']], num('quality'))),
      opt('Mauszeiger zeigen', '', sw(c.cursor, flag('cursor')))),
    box('Clips',
      opt('Länge auf Taste', '', sel(c.replay_s, [[15, '15 s'], [30, '30 s'], [60, '1 min'], [120, '2 min'], [300, '5 min'], [600, '10 min']], num('replay_s'))),
      opt('Kills automatisch speichern', '', sw(c.auto_clip, flag('auto_clip'))),
      opt('Auch Tode speichern', '', sw(c.clip_deaths, flag('clip_deaths'))),
      opt('Vor dem Kill', '', sel(c.pre_s, [5, 10, 15, 20, 30].map((v) => [v, `${v} s`]), num('pre_s'))),
      opt('Nach dem Kill', '', sel(c.post_s, [3, 5, 10, 20].map((v) => [v, `${v} s`]), num('post_s'))),
      opt('Speicherort', 'Hier landen neue Clips', dirField('output')), opt('Musikordner', '', dirField('music_dir'))),
    box('Weitere Ordner', el('p', 'hint', 'Clips aus diesen Ordnern stehen mit in der Bibliothek. Die Dateien bleiben, wo sie sind.'), ...cfg.folders.map(folderRow), folderAdd()),
    box('Kill-Erkennung',
      el('p', 'hint', 'Kills werden über die Kill-Meldung und das rote X von GTA erkannt. Dein Killdot darf jede Form und Größe haben.'),
      opt('Killdot-Farbe', c.look.kill_color && c.look.kill_color === c.look.cross_color ? 'Gleiche Farbe wie dein Crosshair, der Killdot zählt dann nicht allein' : 'Mit fester Farbe zählt schon der Killdot allein als Kill', sel(c.look.kill_color, cols, look('kill_color'))),
      ...(c.look.kill_color ? [opt('Crosshair-Farbe', 'Damit dein Crosshair nicht als Killdot zählt', sel(c.look.cross_color, cross, look('cross_color')))] : [])),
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
    box('Teilen', opt('Discord-Grenze', 'So groß darf eine Datei bei dir sein', sel(c.discord_mb, [[10, '10 MB (ohne Nitro)'], [50, '50 MB (Nitro Basic)'], [500, '500 MB (Nitro)']], num('discord_mb'))), opt(info.user ? `Angemeldet als ${info.user}` : 'Nicht angemeldet', 'Nur für Links nötig', acc), opt('Links verkleinern', 'Spielt dann flüssig direkt im Chat', sw(c.share_small, flag('share_small'))), el('p', 'hint', `KillReaper ${info.version} · Encoder ${info.encoder.replace('h264_', '').toUpperCase()}`)));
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

on('status', refreshStatus);
on('library', load);
on('config', () => refreshInfo().then(() => { if ($('page-settings').classList.contains('is-on')) drawSettings(); }));
on('toast', (p) => { if (p.kind === 'err') say(p.text, true); });
refreshInfo().then(() => { refreshStatus(); load(); });

const T = window.__TAURI__;
const call = (name, args) => T.core.invoke(name, args);
const on = (name, fn) => T.event.listen(name, (e) => fn(e.payload));
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => { const e = document.createElement(tag); if (cls) e.className = cls; if (text != null) e.textContent = text; return e; };
const two = (n) => String(n).padStart(2, '0');
const clock = (s) => `${two(Math.floor(s / 60))}:${two(Math.floor(s % 60))}`;
const kills = (n) => `${n} ${n === 1 ? 'Kill' : 'Kills'}`;
const NAMES = { bild: 'Bild', montage: 'Montage', aufnahme: 'Aufnahme' };
let info, open = false, recFrom = 0, timer;

function say(text, bad) {
  $('msg').textContent = text;
  $('msg').className = bad ? 'bad' : '';
  $('msg').hidden = false;
  clearTimeout(timer);
  timer = setTimeout(() => { $('msg').hidden = true; }, 3000);
}
const guard = (fn) => async (...a) => { try { return await fn(...a); } catch (e) { say(String(e), true); } };
const sub = (id, text) => { $(id).querySelector('small').textContent = text; };

function drawTime() {
  if (open && recFrom) sub('record', clock((Date.now() - recFrom) / 1000));
}
const drawStatus = guard(async () => {
  const s = await call('status'), rec = s.recording != null, c = info.config;
  recFrom = rec ? Date.now() - s.recording * 1000 : 0;
  $('state').className = `state ${rec ? 'rec' : s.buffer ? 'ok' : ''}`;
  $('state').querySelector('span').textContent = rec ? 'Aufnahme läuft' : s.buffer ? `Puffer läuft · ${s.width}×${s.height}` : s.waiting ? 'Wartet auf FiveM' : 'Puffer aus';
  $('clip').disabled = !s.buffer;
  $('record').classList.toggle('rec', rec);
  $('record').querySelector('b').textContent = rec ? 'Aufnahme beenden' : 'Aufnahme starten';
  $('record').querySelector('i').className = `fa-solid ${rec ? 'fa-stop' : 'fa-circle'}`;
  sub('clip', c.replay_s < 60 ? `Letzte ${c.replay_s} Sekunden` : `Letzte ${c.replay_s / 60} min`);
  sub('record', 'Bis du sie beendest');
  drawTime();
});
function drawOptions() {
  const c = info.config, side = ['start', 'center', 'end'];
  document.body.classList.toggle('dim', c.overlay_dim);
  $('panel').style.justifySelf = side[c.overlay_pos % 3];
  $('panel').style.alignSelf = side[Math.floor(c.overlay_pos / 3)];
  $('panel').style.zoom = c.overlay_size / 100;
  const save = (patch) => guard(async () => { await call('set_config', { config: { ...info.config, ...patch } }); });
  const row = (label, value, active, patch) => { const b = el('button', active ? 'an' : '', label); b.append(el('b', '', value)); b.onclick = save(patch); return b; };
  const sw = (label, key) => row(label, c[key] ? 'An' : 'Aus', c[key], { [key]: !c[key] });
  const next = { 0: 720, 720: 1080, 1080: 1440, 1440: 0 }[c.height] ?? 0;
  $('opts').replaceChildren(sw('Puffer', 'replay_on'), sw('Auto-Kills', 'auto_clip'), sw('Mikrofon', 'mic_on'), row('Qualität', { 0: 'Bildschirm', 720: '720p', 1080: '1080p', 1440: '1440p' }[c.height], true, { height: next }));
  for (const [id, key] of [['clip', 'key_clip'], ['record', 'key_record'], ['shot', 'key_shot']]) $(id).querySelector('kbd').textContent = c[key].replace('Ctrl', 'Strg').replace('Shift', 'Umschalt');
}
const refresh = guard(async () => { info = await call('overview'); drawOptions(); await drawStatus(); });

function card(it) {
  const box = el('div', 'it'), pic = el('button', 'pic'), img = el('img'), link = el('button', 'link', it.meta.share ? 'Link kopieren' : 'Hochladen + Link');
  img.alt = '';
  call('thumb', { path: it.path }).then((p) => { img.src = T.core.convertFileSrc(p); }).catch(() => {});
  pic.append(img);
  pic.title = NAMES[it.kind] || 'Clip';
  const k = it.meta.kills;
  if (k.length) pic.append(el('span', '', kills(k.length)));
  if (it.meta.duration) for (const t of k) { const u = el('u'); u.style.left = `${t / it.meta.duration * 100}%`; pic.append(u); }
  pic.onclick = () => {
    if (it.kind === 'bild') return;
    const v = $('play').querySelector('video');
    v.src = T.core.convertFileSrc(it.path);
    v.volume = 0.6;
    $('play').hidden = false;
    v.play().catch(() => {});
  };
  link.dataset.path = it.path;
  link.onclick = guard(async () => {
    if (!it.meta.share) {
      if (!info.user) return say('Melde dich zuerst in der App unter Einstellungen mit Discord an.', true);
      link.disabled = true;
      try {
        it.meta.share = await call('upload', { path: it.path, title: k.length ? kills(k.length) : NAMES[it.kind] || 'Clip' });
      } finally { link.disabled = false; link.textContent = it.meta.share ? 'Link kopieren' : 'Hochladen + Link'; }
    }
    await call('copy_text', { text: it.meta.share.url });
    say('Link kopiert. Einfach in Discord einfügen.');
  });
  const file = el('button', 'link main', 'Für Discord kopieren');
  file.onclick = guard(async () => {
    file.disabled = true; file.textContent = 'Wird vorbereitet …';
    try { await call('copy_file', { path: it.path }); say('Kopiert. In Discord Strg+V drücken.'); } finally { file.disabled = false; file.textContent = 'Für Discord kopieren'; }
  });
  box.append(pic, file, link);
  return box;
}
const drawLast = guard(async () => {
  if (!open) return;
  const l = await call('list');
  $('count').textContent = l.length;
  $('last').replaceChildren(...(l.length ? l.slice(0, 4).map(card) : [el('p', '', 'Noch keine Clips')]));
});

function stopVideo() {
  const v = $('play').querySelector('video');
  v.pause();
  v.removeAttribute('src');
  v.load();
  $('play').hidden = true;
}
const close = () => call('close_overlay');
$('esc').onclick = close;
$('app').onclick = () => call('open_app');
$('clip').onclick = guard(() => call('clip_now'));
$('record').onclick = guard(() => call('toggle_record'));
$('shot').onclick = guard(() => call('screenshot'));
$('play').onclick = (e) => { if (e.target === $('play')) stopVideo(); };
document.body.onpointerdown = (e) => { if (e.target === document.body) close(); };
addEventListener('keydown', (e) => { if (e.key === 'Escape') $('play').hidden ? close() : stopVideo(); });
addEventListener('contextmenu', (e) => e.preventDefault());

on('overlay', (state) => {
  open = state;
  if (!open) { document.body.classList.remove('on'); stopVideo(); return; }
  refresh().then(() => document.body.classList.toggle('on', open));
  drawLast();
});
on('status', () => { if (open) drawStatus(); });
on('config', () => { if (open) refresh(); });
on('library', drawLast);
on('upload', (p) => { const b = document.querySelector(`.link[data-path="${CSS.escape(p.path)}"]`); if (b?.disabled) b.textContent = `${p.text} ${p.value > 0 && p.value < 1 ? `${Math.round(p.value * 100)} %` : '…'}`; });
setInterval(drawTime, 1000);

const ICONS = { ok: 'fa-circle-check', kill: 'fa-crosshairs', err: 'fa-triangle-exclamation', rec: 'fa-circle' };
window.__TAURI__.event.listen('toast', ({ payload }) => {
  const el = document.getElementById('t');
  el.className = payload.kind;
  el.querySelector('i').className = `fa-solid ${ICONS[payload.kind] || ICONS.ok}`;
  el.querySelector('span').textContent = payload.text;
});

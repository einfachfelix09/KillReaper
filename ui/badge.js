const two = (n) => String(n).padStart(2, '0');
let from = 0;
window.__TAURI__.event.listen('badge', ({ payload }) => { from = payload == null ? 0 : Date.now() - payload * 1000; draw(); });
function draw() {
  if (!from) return;
  const s = Math.max(0, Math.floor((Date.now() - from) / 1000));
  document.getElementById('t').textContent = `${s >= 3600 ? `${Math.floor(s / 3600)}:` : ''}${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
}
setInterval(draw, 500);

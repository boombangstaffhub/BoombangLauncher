// Todo lo que corre dentro de las páginas del juego (antes game-preload.js en Electron), en un solo script.
if (!window.__BB_GAME_SCRIPTS__) {
  window.__BB_GAME_SCRIPTS__ = true;
  require('../game-preload.js');
  installExec();
}

// Lo que el launcher le pide al marco del juego (accesos rápidos, qué minijuego hay, ping que se ve en pantalla).
// Solo operaciones con nombre: nunca se ejecuta código que llegue de fuera.
function installExec() {
  const bridge = window.__bbBridge;
  if (!bridge || !bridge.inFrame || location.hostname !== 'static.boombang.tv') return;
  bridge.ipcRenderer.on('__bb_exec', async (_e, msg) => {
    if (!msg || typeof msg !== 'object') return;
    let value = null;
    try {
      const fn = OPS[String(msg.op || '')];
      if (fn) value = await fn(msg.arg);
    } catch (e) { value = { ok: false, message: String((e && e.message) || e) }; }
    bridge.invoke('internal:exec-result', [Number(msg.id) || 0, value === undefined ? null : value]).catch(() => {});
  });
}

const sleep = ms => new Promise(r => setTimeout(r, ms));
const norm = v => String(v || '').replace(/\s+/g, ' ').trim().toLowerCase();
const visible = el => {
  if (!el) return false;
  const r = el.getBoundingClientRect();
  const s = getComputedStyle(el);
  return r.width > 0 && r.height > 0 && s.display !== 'none' && s.visibility !== 'hidden' && s.opacity !== '0';
};
function clickLabel(label, options = {}) {
  const wanted = norm(label);
  const contains = !!options.contains;
  for (const el of document.querySelectorAll('button,[role="button"],a,[tabindex],div,span')) {
    if (!visible(el)) continue;
    const text = norm(el.innerText || el.textContent || el.getAttribute('aria-label'));
    if (!text) continue;
    if (!(contains ? text.includes(wanted) : text === wanted)) continue;
    let node = el;
    for (let i = 0; i < 10 && node; i++, node = node.parentElement) {
      if (!visible(node)) continue;
      const r = node.getBoundingClientRect();
      const style = getComputedStyle(node);
      if (style.cursor === 'pointer' || node.matches('button,[role="button"],a')) {
        try { node.click(); return true; } catch (_) {}
        try {
          node.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
          node.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
          node.dispatchEvent(new MouseEvent('click', { bubbles: true }));
          return true;
        } catch (_) {}
      }
      if (r.width > 0 && r.height > 0 && style.pointerEvents !== 'none') {
        try { node.click(); return true; } catch (_) {}
      }
    }
  }
  return false;
}
const DIRECT = { areas: ['áreas', 'areas'], games: ['juegos'], islands: ['islas'], houses: ['casas'], search: ['buscar'] };

const OPS = {
  async 'quick-action'(action) {
    const name = String(action || '');
    if (name === 'open-games') {
      if (clickLabel('juegos')) { await sleep(650); return { ok: true, message: 'Menú Juegos abierto.' }; }
      return /\bjuegos\b/i.test(String(document.body?.innerText || '')) ? { ok: true, message: 'Menú Juegos abierto.' } : { ok: false, message: 'No pude abrir el menú Juegos.' };
    }
    if (DIRECT[name]) {
      for (const label of DIRECT[name]) if (clickLabel(label)) return { ok: true, message: label + ' abierto.' };
      return { ok: false, message: 'No encontré ' + name + ' en la interfaz actual.' };
    }
    return { ok: false, message: 'Acceso rápido no reconocido.' };
  },
  'game-context'() {
    return { active: window.__BB_ACTIVE_MINIGAME__ || 'unknown', url: location.href };
  },
  'display-ping'() {
    const text = String(document.body?.innerText || document.documentElement?.innerText || '').replace(/\s+/g, ' ');
    const m = text.match(/(?:\bping\b|latencia)\s*[:=]?\s*(\d{1,4})\s*ms/i);
    return m ? Number(m[1]) : null;
  }
};

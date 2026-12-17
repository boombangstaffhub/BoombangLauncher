// Puente entre las páginas (launcher, BB Hub, juego) y el núcleo en Rust.
// Imita la parte de Electron que usaban las páginas: ipcRenderer.invoke / send / on.
//   - Páginas del launcher y del Hub, y el marco de arriba del juego: llaman a Rust directamente (Tauri).
//   - El marco del juego (static.boombang.tv dentro de www.boombang.tv) no puede: pasa sus llamadas al marco de
//     arriba con postMessage y este las reenvía. Solo se aceptan mensajes de los marcos de BoomBang.
//   - Rust avisa a las páginas con window.__bbEmit(canal, datos); el marco de arriba lo reparte a sus marcos hijos.
(function () {
  if (window.__bbBridge) return;
  const GAME_ORIGIN = 'https://static.boombang.tv';
  const inFrame = (() => { try { return window.top !== window; } catch (_) { return true; } })();
  const listeners = new Map();
  const pending = new Map();
  let seq = 0;

  function tauriInvoke(ch, args) {
    const t = window.__TAURI_INTERNALS__;
    if (!t || typeof t.invoke !== 'function') return Promise.reject(new Error('Launcher no disponible.'));
    return t.invoke('bb_invoke', { ch: String(ch), args: Array.isArray(args) ? args : [] });
  }
  function invokeHost(ch, args) {
    if (!inFrame) return tauriInvoke(ch, args);
    return new Promise((resolve, reject) => {
      const id = ++seq;
      pending.set(id, { resolve, reject });
      try { window.parent.postMessage({ __bb: 'inv', id, ch: String(ch), args: args || [] }, '*'); }
      catch (e) { pending.delete(id); reject(e); }
      setTimeout(() => { if (pending.has(id)) { pending.delete(id); reject(new Error('Sin respuesta del launcher.')); } }, 60000);
    });
  }
  function emitLocal(ch, payload) {
    const set = listeners.get(ch);
    if (!set) return;
    for (const fn of [...set]) { try { fn({ sender: null }, payload); } catch (e) { console.error(e); } }
  }
  const childFrames = () => [...document.querySelectorAll('iframe')].map(f => { try { return f.contentWindow; } catch (_) { return null; } }).filter(Boolean);

  window.addEventListener('message', e => {
    const d = e.data;
    if (!d || typeof d !== 'object' || typeof d.__bb !== 'string') return;
    if (!inFrame && d.__bb === 'inv') {
      // Llamada de un marco hijo: solo del juego (static.boombang.tv) y solo de un marco de esta página.
      if (e.origin !== GAME_ORIGIN || !childFrames().includes(e.source)) return;
      const src = e.source;
      tauriInvoke(d.ch, d.args).then(
        v => src.postMessage({ __bb: 'res', id: d.id, ok: true, v }, GAME_ORIGIN),
        err => src.postMessage({ __bb: 'res', id: d.id, ok: false, v: String((err && err.message) || err) }, GAME_ORIGIN));
      return;
    }
    if (inFrame && e.source === window.parent) {
      if (d.__bb === 'res') {
        const p = pending.get(d.id); if (!p) return;
        pending.delete(d.id);
        if (d.ok) p.resolve(d.v); else p.reject(new Error(d.v));
      } else if (d.__bb === 'evt') emitLocal(d.ch, d.p);
    }
  });

  // Rust -> página (y de aquí a los marcos del juego).
  window.__bbEmit = (ch, payload) => {
    emitLocal(ch, payload);
    if (!inFrame) for (const w of childFrames()) { try { w.postMessage({ __bb: 'evt', ch, p: payload }, GAME_ORIGIN); } catch (_) {} }
    return true;
  };

  const ipcRenderer = {
    invoke: (ch, ...args) => invokeHost(ch, args),
    send: (ch, ...args) => { invokeHost(ch, args).catch(() => {}); },
    on: (ch, fn) => { if (!listeners.has(ch)) listeners.set(ch, new Set()); listeners.get(ch).add(fn); return ipcRenderer; },
    once: (ch, fn) => { const w = (e, p) => { ipcRenderer.removeListener(ch, w); fn(e, p); }; return ipcRenderer.on(ch, w); },
    removeListener: (ch, fn) => { const s = listeners.get(ch); if (s) s.delete(fn); return ipcRenderer; },
    removeAllListeners: ch => { listeners.delete(ch); return ipcRenderer; }
  };
  window.__bbBridge = { ipcRenderer, invoke: invokeHost, inFrame };
})();

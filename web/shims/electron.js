// Lo poco de Electron que usan los scripts del juego, hecho con el puente del launcher.
const bridge = window.__bbBridge;
module.exports = {
  ipcRenderer: bridge.ipcRenderer,
  // En WebView2 los scripts del launcher ya corren en el mundo de la página: se evalúa tal cual.
  webFrame: { executeJavaScript: code => new Promise((resolve, reject) => { try { resolve((0, eval)(String(code))); } catch (e) { reject(e); } }) },
  contextBridge: { exposeInMainWorld: (key, value) => { window[key] = value; } }
};

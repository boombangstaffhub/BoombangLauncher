// window.bb para la ventana del launcher: lo mismo que daba preload.js en la versión de Electron.
(function () {
  const ipc = window.__bbBridge.ipcRenderer;
  const on = ch => cb => { const h = (_e, d) => cb(d); ipc.on(ch, h); return () => ipc.removeListener(ch, h); };
  const inv = ch => (...a) => ipc.invoke(ch, ...a);
  window.bb = {
    profiles: { list: inv('profiles:list'), add: inv('profiles:add'), rename: inv('profiles:rename'), delete: inv('profiles:delete'), logout: inv('profiles:logout'), hasSession: inv('profiles:hasSession') },
    auth: { has: inv('auth:has'), clear: inv('auth:clear') },
    game: { launch: inv('game:launch'), close: inv('game:close') },
    settings: { get: inv('settings:get'), save: inv('settings:save') },
    server: { check: inv('server:check'), onStatus: on('server:status') },
    cache: { clear: inv('cache:clear'), clearAll: inv('cache:clear-all') },
    news: { fetch: inv('news:fetch') },
    launcher: { show: inv('launcher:show'), hide: inv('launcher:hide'), gamesOpen: inv('games:count'), onGames: on('games:count') },
    client: { openPanel: inv('client:open-panel') },
    app: { openExternal: inv('app:openExternal'), openPath: inv('app:openPath'), openDataFolder: inv('app:openDataFolder'), version: inv('app:version') },
    subir: { get: inv('subir:get'), save: inv('subir:save'), start: inv('subir:start'), stop: inv('subir:stop'), onLog: on('subir:log'), onStatus: on('subir:status') },
    diagnostics: { get: inv('diagnostics:get') },
    alerts: { onChime: on('alerts:chime') },
    update: { check: inv('update:check'), apply: inv('update:apply'), onProgress: on('update:progress'), onAvailable: on('update:available') }
  };
})();

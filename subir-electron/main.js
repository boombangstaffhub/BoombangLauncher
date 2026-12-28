// Motor de «Subir datos» para el BoomBang Launcher 2.x (Rust).
// Es la misma lógica de la 1.9.4 (subir-datos.js, sin cambios), que va con Electron porque Electron
// tiene ventanas invisibles de verdad (offscreen) y siguen funcionando aunque se apaguen las pantallas.
// El launcher lo abre con: --port=N --token=T --data=CARPETA  y hablan por 127.0.0.1 con una línea JSON por mensaje.
const { app } = require('electron');
const net = require('net');
const path = require('path');

const arg = name => { const a = process.argv.find(x => x.startsWith(`--${name}=`)); return a ? a.slice(name.length + 3) : ''; };
const PORT = Number(arg('port'));
const TOKEN = arg('token');
const DATA = arg('data');
if (!PORT || !TOKEN) { app.quit(); process.exit(0); }

if (DATA) {
  app.setPath('userData', DATA);
  app.setPath('sessionData', path.join(DATA, 'sesion'));
}
app.setAppUserModelId('tv.boombang.launcher.subir');
// Lo mismo que el launcher 1.9.4: que el juego no se frene por estar escondido.
app.commandLine.appendSwitch('disable-background-timer-throttling');
app.commandLine.appendSwitch('disable-renderer-backgrounding');
app.commandLine.appendSwitch('disable-backgrounding-occluded-windows');
app.commandLine.appendSwitch('disable-features', 'CalculateNativeWinOcclusion');

let sock = null;
function send(obj) {
  try { if (sock && !sock.destroyed) sock.write(JSON.stringify(obj) + '\n'); } catch (_) {}
}

app.on('window-all-closed', () => { /* sin ventanas propias: no salir */ });

app.whenReady().then(() => {
  const { createSubirDatos } = require('./subir-datos');
  const mgr = createSubirDatos({
    notify: (ch, data) => send({ ev: ch, data }),
    save: cfg => send({ ev: 'save', data: cfg })
  });

  let quitting = false;
  const finish = async reason => {
    if (quitting) return; quitting = true;
    try { await mgr.stop(reason); } catch (_) {}
    send({ ev: 'subir:status', data: mgr.status() });
    setTimeout(() => app.exit(0), 300);
  };

  sock = net.connect(PORT, '127.0.0.1', () => send({ hello: TOKEN }));
  sock.setEncoding('utf8');
  let buf = '';
  sock.on('data', chunk => {
    buf += chunk;
    let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, i).trim(); buf = buf.slice(i + 1);
      if (!line) continue;
      let m; try { m = JSON.parse(line); } catch (_) { continue; }
      handle(m).catch(e => send({ ev: 'subir:log', data: { t: Date.now(), kind: 'fail', tag: '', msg: `Error: ${e && e.message || e}` } }));
    }
  });
  // Si el launcher se cierra (o se cae), se para todo.
  sock.on('close', () => finish('launcher cerrado'));
  sock.on('error', () => finish('launcher cerrado'));

  async function handle(m) {
    if (m.cmd === 'start') {
      const r = await mgr.start(m.data);
      send({ ev: 'started', data: r });
    } else if (m.cmd === 'live') {
      mgr.live(m.data);
    } else if (m.cmd === 'stop') {
      await finish(m.reason || '');
    }
  }
});

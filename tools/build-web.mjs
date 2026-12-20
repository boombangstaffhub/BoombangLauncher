// Prepara la parte web del launcher para Tauri (carpeta dist-web):
//   - launcher (index.html + renderer.js + estilos + diseños)
//   - BB Hub en ventana aparte (hub.html)
//   - game-inject.js: los scripts del juego en un solo archivo (con los archivos que leían del disco dentro)
import { build } from 'esbuild';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const out = path.join(root, 'dist-web');
const r = p => path.join(root, p);
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(path.join(out, 'assets', 'fonts'), { recursive: true });

// ---- archivos que los scripts del juego leían con fs
const vfs = {};
for (const f of ['client-hub.css', 'client-hub.js', 'style.css']) vfs[f] = { b64: false, data: fs.readFileSync(r(f), 'utf8') };
for (const f of ['assets/liana.png', 'assets/fonts/baloo-2-latin-600-normal.woff2', 'assets/fonts/baloo-2-latin-800-normal.woff2']) vfs[f] = { b64: true, data: fs.readFileSync(r(f)).toString('base64') };
fs.writeFileSync(r('web/shims/vfs.generated.js'), 'module.exports = ' + JSON.stringify(vfs) + ';\n');

const alias = { electron: r('web/shims/electron.js'), fs: r('web/shims/fs.js'), path: r('web/shims/path.js') };
await build({
  entryPoints: [r('web/game-entry.js')],
  bundle: true, format: 'iife', platform: 'browser', target: 'chrome110', outfile: path.join(out, 'game-inject.js'),
  alias, define: { 'process.argv': 'window.__BB_ARGV__', 'process.platform': '"win32"', '__dirname': '""' },
  logLevel: 'warning', legalComments: 'none', minify: false
});
fs.copyFileSync(r('web/bridge.js'), path.join(out, 'bridge.js'));

// ---- launcher
let html = fs.readFileSync(r('index.html'), 'utf8');
html = html.replace(/<script/, '<script src="bridge.js"></script>\n  <script src="launcher-api.js"></script>\n  <script');
fs.writeFileSync(path.join(out, 'index.html'), html);
for (const f of ['style.css', 'renderer.js', 'galaxy.js', 'client-hub.css', 'client-hub.js', 'subir.js']) fs.copyFileSync(r(f), path.join(out, f));
fs.copyFileSync(r('web/launcher-api.js'), path.join(out, 'launcher-api.js'));
for (const f of ['icon.png', 'icon.ico', 'liana.png', 'subir-favoritas.png', 'subir-baldosas.png', 'subir-reconecta.svg']) fs.copyFileSync(r('assets/' + f), path.join(out, 'assets', f));

// ---- BB Hub en ventana aparte: las fuentes como data: (igual que dentro del juego)
const face = (w, f) => `@font-face{font-family:"BB Baloo";font-style:normal;font-weight:${w};font-display:swap;src:url(data:font/woff2;base64,${vfs[f].data}) format("woff2")}`;
fs.writeFileSync(path.join(out, 'hub-fonts-data.js'), 'window.__BB_HUB_FONTS__ = ' + JSON.stringify(face(600, 'assets/fonts/baloo-2-latin-600-normal.woff2') + face(800, 'assets/fonts/baloo-2-latin-800-normal.woff2')) + ';\n');
fs.copyFileSync(r('web/hub.html'), path.join(out, 'hub.html'));
// ---- los scripts que el núcleo (Rust) ejecuta dentro de la página de Discord: los mismos de discord.js
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const d = require(r('discord.js'));
const src = fs.readFileSync(r('discord.js'), 'utf8');
const pageCss = /const PAGE_CSS = `([\s\S]*?)`;/.exec(src)[1];
const stay = /wc\.executeJavaScript\(`(\(function\(\)\{const stay=[\s\S]*?\}\)\(\);)`\)/.exec(src)[1].replace('${HOME}', d.HOME);
fs.writeFileSync(path.join(out, 'discord-snippets.json'), JSON.stringify({
  list: d.LIST_SOURCE, closePopouts: d.CLOSE_POPOUTS_SOURCE, pageCss, stayInBrowser: stay,
  status: d.STATUS_SOURCE('__WANT__'), addFriend: d.ADD_FRIEND_SOURCE('__USER__'), home: d.HOME
}, null, 1));
console.log('dist-web listo:', fs.readdirSync(out).join(', '));

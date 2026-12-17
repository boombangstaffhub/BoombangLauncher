// Los archivos que los scripts del juego leían del disco van metidos dentro del script (ver tools/build-web.mjs).
const VFS = require('./vfs.generated.js');
const key = p => String(p || '').replace(/\\/g, '/').replace(/^\.?\/+/, '');
function readFileSync(p, enc) {
  const k = key(p), f = VFS[k];
  if (!f) { const e = new Error('ENOENT: ' + k); e.code = 'ENOENT'; throw e; }
  const text = () => (f.b64 ? decodeURIComponent(escape(atob(f.data))) : f.data);
  if (enc) return text();
  return { toString: e => (e === 'base64' ? (f.b64 ? f.data : btoa(unescape(encodeURIComponent(f.data)))) : text()) };
}
module.exports = { readFileSync, existsSync: p => Boolean(VFS[key(p)]) };

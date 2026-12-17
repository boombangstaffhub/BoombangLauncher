// Notas de una versión sacadas de CHANGELOG.md (para la Release de GitHub). Uso: node tools/notes.mjs 2.0.0
import fs from 'node:fs';
const version = String(process.argv[2] || '').replace(/^v/i, '');
const text = fs.readFileSync(new URL('../CHANGELOG.md', import.meta.url), 'utf8');
const re = /^##\s+v?(\d+\.\d+\.\d+)[^\n]*\n([\s\S]*?)(?=^##\s|(?![\s\S]))/gm;
let m, out = '';
while ((m = re.exec(text))) if (m[1] === version) { out = m[2].trim(); break; }
process.stdout.write(out || `Versión ${version}`);

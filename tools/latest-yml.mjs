// latest.yml para que la 1.9.x (electron-updater) encuentre y verifique la 2.0, y para el actualizador de la 2.x.
// Uso: node tools/latest-yml.mjs <instalador.exe> <versión> > latest.yml
import fs from 'node:fs';
import crypto from 'node:crypto';
import path from 'node:path';
const [file, version] = process.argv.slice(2);
const data = fs.readFileSync(file);
const sha512 = crypto.createHash('sha512').update(data).digest('base64');
const name = path.basename(file);
process.stdout.write(`version: ${version}
files:
  - url: ${name}
    sha512: ${sha512}
    size: ${data.length}
path: ${name}
sha512: ${sha512}
releaseDate: '${new Date().toISOString()}'
`);

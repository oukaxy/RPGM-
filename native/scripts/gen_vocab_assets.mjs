import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { ID_W, ID_X, ID_AMBIG, EN_W, EN_SKIP, FOREIGN_W } from '../../lang-vocab.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(__dirname, '../crates/rpgtl-core/assets/vocab');
fs.mkdirSync(outDir, { recursive: true });

const sets = {
  id_w: ID_W,
  id_x: ID_X,
  id_ambig: ID_AMBIG,
  en_w: EN_W,
  en_skip: EN_SKIP,
  foreign_w: FOREIGN_W,
};

for (const [name, set] of Object.entries(sets)) {
  const words = [...set].map((w) => w.trim().toLowerCase()).filter(Boolean).sort();
  fs.writeFileSync(path.join(outDir, `${name}.txt`), words.join('\n') + '\n', 'utf8');
  console.log(`${name}.txt: ${words.length} words`);
}

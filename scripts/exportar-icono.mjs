// Renderiza los SVG del ícono de TECNO NAV a PNG por tamaño (Chromium headless, fondo
// transparente) y arma un .ico de Windows con entradas PNG. Solo librería estándar de Node.
//   node scripts\exportar-icono.mjs assets\icono\maestro assets\icono\windows <chromium>
import { spawnSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync, existsSync, mkdtempSync } from 'node:fs';
import { join } from 'node:path';
import { tmpdir } from 'node:os';

const [maestro, salida, chromium] = process.argv.slice(2);
mkdirSync(salida, { recursive: true });

// Cortes: hasta 32 px el dibujo grueso; desde 40 px el maestro.
const sizes = [
  [16, 'tecnonav-icono-app-pequeno.svg'],
  [20, 'tecnonav-icono-app-pequeno.svg'],
  [24, 'tecnonav-icono-app-pequeno.svg'],
  [32, 'tecnonav-icono-app-pequeno.svg'],
  [40, 'tecnonav-icono-app.svg'],
  [48, 'tecnonav-icono-app.svg'],
  [64, 'tecnonav-icono-app.svg'],
  [256, 'tecnonav-icono-app.svg'],
];

const tmp = mkdtempSync(join(tmpdir(), 'tecnonav-ico-'));
const pngs = [];
for (const [size, file] of sizes) {
  const svg = readFileSync(join(maestro, file), 'utf8');
  const html = `<!doctype html><html><head><style>html,body{margin:0;padding:0;background:transparent}svg{display:block;width:${size}px;height:${size}px}</style></head><body>${svg}</body></html>`;
  const page = join(tmp, `p${size}.html`);
  writeFileSync(page, html);
  const out = join(salida, `tecnonav-${size}.png`);
  const run = spawnSync(chromium, [
    '--hide-scrollbars', '--force-device-scale-factor=1', '--default-background-color=00000000',
    `--window-size=${size},${size}`, `--screenshot=${out}`, 'file:///' + page.replaceAll('\\', '/'),
  ], { stdio: 'ignore' });
  if (run.status !== 0 || !existsSync(out)) throw new Error(`no se pudo renderizar ${size}px`);
  const bytes = readFileSync(out);
  const w = bytes.readUInt32BE(16), h = bytes.readUInt32BE(20);
  if (w !== size || h !== size) throw new Error(`${size}px salió de ${w}x${h}`);
  pngs.push([size, bytes]);
  console.log(`png ${size}x${size} ${bytes.length} bytes`);
}

// ICO: cabecera de 6 bytes, 16 bytes por entrada y luego los PNG.
const header = Buffer.alloc(6);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(pngs.length, 4);
const entries = [];
let offset = 6 + 16 * pngs.length;
for (const [size, bytes] of pngs) {
  const e = Buffer.alloc(16);
  e.writeUInt8(size >= 256 ? 0 : size, 0);
  e.writeUInt8(size >= 256 ? 0 : size, 1);
  e.writeUInt8(0, 2);
  e.writeUInt8(0, 3);
  e.writeUInt16LE(1, 4);
  e.writeUInt16LE(32, 6);
  e.writeUInt32LE(bytes.length, 8);
  e.writeUInt32LE(offset, 12);
  offset += bytes.length;
  entries.push(e);
}
const ico = Buffer.concat([header, ...entries, ...pngs.map(([, b]) => b)]);
writeFileSync(join(salida, 'tecnonav.ico'), ico);
console.log(`ico ${pngs.length} tamaños, ${ico.length} bytes`);

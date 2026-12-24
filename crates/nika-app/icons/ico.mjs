// Writes icon.ico from the PNG files beside it: a 6-byte header, one 16-byte entry per image, then the PNG bytes
// as they are. tauri-build needs the file for Windows.
//   node crates/nika-app/icons/ico.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const DIR = path.dirname(fileURLToPath(import.meta.url));
const SIZES = [
  [32, '32x32.png'],
  [128, '128x128.png'],
];

const images = SIZES.map(([size, name]) => ({ size, bytes: fs.readFileSync(path.join(DIR, name)) }));
const header = Buffer.alloc(6);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(images.length, 4);

let offset = header.length + images.length * 16;
const entries = images.map(({ size, bytes }) => {
  const entry = Buffer.alloc(16);
  entry.writeUInt8(size, 0);
  entry.writeUInt8(size, 1);
  entry.writeUInt16LE(1, 4);
  entry.writeUInt16LE(32, 6);
  entry.writeUInt32LE(bytes.length, 8);
  entry.writeUInt32LE(offset, 12);
  offset += bytes.length;
  return entry;
});

fs.writeFileSync(path.join(DIR, 'icon.ico'), Buffer.concat([header, ...entries, ...images.map((image) => image.bytes)]));

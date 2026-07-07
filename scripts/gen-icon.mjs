// Generates a 1024x1024 placeholder app icon (rounded square, indigo gradient
// with a soundwave glyph) as a PNG, with no external deps. Replace with real
// branded art later — `npm run tauri icon <file>` regenerates the icon set.
import { deflateSync } from "node:zlib";
import { writeFileSync } from "node:fs";

const S = 1024;
const buf = Buffer.alloc(S * S * 4);

function px(x, y, r, g, b, a) {
  const i = (y * S + x) * 4;
  buf[i] = r;
  buf[i + 1] = g;
  buf[i + 2] = b;
  buf[i + 3] = a;
}

// Rounded-rect mask
const radius = 220;
function inRounded(x, y) {
  const rx = Math.min(x, S - 1 - x);
  const ry = Math.min(y, S - 1 - y);
  if (rx >= radius || ry >= radius) return true;
  const dx = radius - rx;
  const dy = radius - ry;
  return dx * dx + dy * dy <= radius * radius;
}

// Diagonal gradient from #4f46e5 -> #a78bfa
const c0 = [0x4f, 0x46, 0xe5];
const c1 = [0xa7, 0x8b, 0xfa];

for (let y = 0; y < S; y++) {
  for (let x = 0; x < S; x++) {
    if (!inRounded(x, y)) {
      px(x, y, 0, 0, 0, 0);
      continue;
    }
    const t = (x + y) / (2 * S);
    let r = Math.round(c0[0] + (c1[0] - c0[0]) * t);
    let g = Math.round(c0[1] + (c1[1] - c0[1]) * t);
    let b = Math.round(c0[2] + (c1[2] - c0[2]) * t);

    // Soundwave: 5 vertical bars, white, centered.
    const cx = x - S / 2;
    const cy = y - S / 2;
    const bars = [
      [-320, 120],
      [-170, 240],
      [0, 340],
      [170, 240],
      [320, 120],
    ];
    let onBar = false;
    for (const [bx, bh] of bars) {
      if (Math.abs(cx - bx) <= 45 && Math.abs(cy) <= bh) {
        onBar = true;
        break;
      }
    }
    if (onBar) {
      r = g = b = 255;
    }
    px(x, y, r, g, b, 255);
  }
}

// --- PNG encoding ---
const crcTable = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();
function crc32(b) {
  let c = 0xffffffff;
  for (let i = 0; i < b.length; i++) c = crcTable[(c ^ b[i]) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}
function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, "ascii");
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crc]);
}

const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(S, 0);
ihdr.writeUInt32BE(S, 4);
ihdr[8] = 8; // bit depth
ihdr[9] = 6; // RGBA
// Add filter byte (0) per scanline
const raw = Buffer.alloc(S * (S * 4 + 1));
for (let y = 0; y < S; y++) {
  raw[y * (S * 4 + 1)] = 0;
  buf.copy(raw, y * (S * 4 + 1) + 1, y * S * 4, (y + 1) * S * 4);
}
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk("IHDR", ihdr),
  chunk("IDAT", deflateSync(raw, { level: 9 })),
  chunk("IEND", Buffer.alloc(0)),
]);

const out = process.argv[2] || "src-tauri/icon-source.png";
writeFileSync(out, png);
console.log(`wrote ${out} (${png.length} bytes)`);

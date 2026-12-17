'use strict';

const zlib = require('zlib');

/**
 * Programmatically creates a crisp 32x32 PNG tray icon (music eighth-notes)
 * so the app needs zero external image binaries and renders sharply on
 * macOS Retina Menu Bar (as template image) and Windows Taskbar Tray.
 */

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c ^= buf[i];
    for (let k = 0; k < 8; k++) {
      c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
  }
  return (c ^ 0xffffffff) >>> 0;
}

function pngChunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length, 0);
  const typeBuf = Buffer.from(type, 'ascii');
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(Buffer.concat([typeBuf, data])), 0);
  return Buffer.concat([len, typeBuf, data, crcBuf]);
}

function createTrayIconPng(isMacTemplate = process.platform === 'darwin') {
  const size = 32;
  const rgba = Buffer.alloc(size * size * 4, 0);

  const setPixel = (x, y, r, g, b, a) => {
    const ix = Math.round(x);
    const iy = Math.round(y);
    if (ix < 0 || ix >= size || iy < 0 || iy >= size) return;
    const idx = (iy * size + ix) * 4;
    const alpha = Math.max(rgba[idx + 3], Math.min(255, Math.round(a)));
    rgba[idx] = r;
    rgba[idx + 1] = g;
    rgba[idx + 2] = b;
    rgba[idx + 3] = alpha;
  };

  // On macOS template images use black pixels with alpha; on Windows use crisp white/accent pixels
  const color = isMacTemplate ? [0, 0, 0] : [255, 255, 255];

  const drawFilledCircle = (cx, cy, radius) => {
    for (let y = Math.floor(cy - radius - 1); y <= Math.ceil(cy + radius + 1); y++) {
      for (let x = Math.floor(cx - radius - 1); x <= Math.ceil(cx + radius + 1); x++) {
        const d = Math.hypot(x - cx, y - cy);
        if (d <= radius + 0.6) {
          const cov = Math.max(0, Math.min(1, radius + 0.6 - d));
          setPixel(x, y, color[0], color[1], color[2], cov * 255);
        }
      }
    }
  };

  const drawRect = (x0, y0, x1, y1) => {
    for (let y = y0; y <= y1; y++) {
      for (let x = x0; x <= x1; x++) {
        setPixel(x, y, color[0], color[1], color[2], 255);
      }
    }
  };

  // Draw beamed double eighth-note silhouette
  // Left note head
  drawFilledCircle(9.5, 23.5, 3.6);
  // Right note head
  drawFilledCircle(22.5, 21.0, 3.6);
  // Left stem
  drawRect(11, 8, 13, 23);
  // Right stem
  drawRect(24, 5, 26, 21);
  // Slanted top beam
  for (let x = 11; x <= 26; x++) {
    const t = (x - 11) / 15;
    const topY = Math.round(8 - t * 3);
    drawRect(x, topY, x, topY + 3);
  }

  // Encode raw PNG
  const raw = Buffer.alloc((size * 4 + 1) * size);
  for (let y = 0; y < size; y++) {
    const rowStart = y * (size * 4 + 1);
    raw[rowStart] = 0; // filter: None
    rgba.copy(raw, rowStart + 1, y * size * 4, (y + 1) * size * 4);
  }

  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const signature = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
  return Buffer.concat([
    signature,
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', zlib.deflateSync(raw)),
    pngChunk('IEND', Buffer.alloc(0))
  ]);
}

module.exports = { createTrayIconPng };

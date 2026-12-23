// Station covers: the square picture each station has in the library. A station's
// own logo, or, without one, a generated cover: a stack of pulse lines in the
// station's own colours, shaped by its name. Each cover also gives the station its
// accent colour, used on its page.

export const SLEEVE = 512;

/** The station's hues, from its name. */
function hues(name) {
  const r = rng((name || "").trim().toLowerCase() || "untitled");
  // A station with no name yet wears the app's own green.
  if (!(name || "").trim()) return { h: 88, h2: 140, r };
  const h = Math.floor(r() * 360);
  return { h, h2: (h + 30 + Math.floor(r() * 60)) % 360, r };
}

const images = new Map();
function loadImage(url) {
  if (!images.has(url)) {
    images.set(url, new Promise((done, fail) => {
      const img = new Image();
      img.onload = () => done(img);
      img.onerror = fail;
      img.src = url;
    }));
  }
  return images.get(url);
}

/**
 * Draws a cover into `canvas` (any size, square). `logo` is an image URL or null.
 * @returns {Promise<HTMLCanvasElement>}
 */
export async function drawSleeve(canvas, { name, logo }) {
  const s = canvas.width;
  const x = canvas.getContext("2d");
  x.setTransform(1, 0, 0, 1, 0, 0);
  x.clearRect(0, 0, s, s);
  if (logo) {
    try {
      const img = await loadImage(logo);
      x.fillStyle = "#000";
      x.fillRect(0, 0, s, s);
      x.imageSmoothingQuality = "high";
      const k = Math.max(s / img.width, s / img.height);
      const w = img.width * k, h = img.height * k;
      x.drawImage(img, (s - w) / 2, (s - h) / 2, w, h);
      return canvas;
    } catch {
      // fall through to a generated cover
    }
  }
  pulse(x, s, name);
  return canvas;
}

export async function sleeveFor(station) {
  const c = document.createElement("canvas");
  // A logo keeps its own size (256 x 256 from Studio), so it is resampled only once, when drawn.
  let side = SLEEVE;
  if (station.logo) {
    try {
      const img = await loadImage(station.logo);
      side = Math.min(SLEEVE, Math.max(img.width, img.height));
    } catch {
      // drawSleeve falls back to a generated cover
    }
  }
  c.width = c.height = side;
  return drawSleeve(c, station);
}

/**
 * The station's accent, from its cover: the most common strong hue, brought to a
 * lightness that reads on the dark slate ground. Grey covers fall back to the name's hue.
 * @returns {{h:number, s:number}}
 */
export function accentOf(canvas, name) {
  const a = sampledAccent(canvas, name);
  const h = awayFromStates(a.h);
  return { h, s: a.s, l: fillLightness(h, a.s) };
}

/**
 * Accent fills sit at 60% lightness. Some hues (blues, violets) are too dark there for
 * the ink on them to reach 4.5:1, so those step up until it does.
 */
function fillLightness(h, s) {
  const ink = 0.0062; // relative luminance of #0c1118
  for (let l = 60; l < 80; l += 2) {
    if ((luminance(h, s, l) + 0.05) / (ink + 0.05) >= 4.6) return l;
  }
  return 80;
}

function luminance(h, s, l) {
  s /= 100;
  l /= 100;
  const k = (n) => (n + h / 30) % 12;
  const f = (n) => l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k(n) - 3, 9 - k(n), 1));
  const lin = (c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
  return 0.2126 * lin(f(0)) + 0.7152 * lin(f(8)) + 0.0722 * lin(f(4));
}

/** Amber means "the game is running" and red means "won't play": a station never takes those hues. */
function awayFromStates(h) {
  h = ((h % 360) + 360) % 360;
  if (h >= 338 || h < 18) return 325;
  if (h >= 18 && h < 58) return h < 32 ? 325 : 60;
  return h;
}

/** The app's own green, for a station with nothing of its own yet. */
export const APP_ACCENT = { h: 88, s: 72, l: 60 };

function sampledAccent(canvas, name) {
  const n = 24;
  const c = document.createElement("canvas");
  c.width = c.height = n;
  const x = c.getContext("2d", { willReadFrequently: true });
  x.drawImage(canvas, 0, 0, n, n);
  const px = x.getImageData(0, 0, n, n).data;
  const bins = new Float32Array(36);
  const sat = new Float32Array(36);
  for (let i = 0; i < px.length; i += 4) {
    const [h, s, l] = hsl(px[i], px[i + 1], px[i + 2]);
    if (s < 0.25 || l < 0.12 || l > 0.92) continue;
    const w = s * (1 - Math.abs(l - 0.5) * 1.4);
    const b = Math.floor(h / 10) % 36;
    bins[b] += w;
    sat[b] += s * w;
  }
  let best = -1, most = 0;
  for (let b = 0; b < 36; b++) {
    const around = bins[b] + 0.5 * (bins[(b + 35) % 36] + bins[(b + 1) % 36]);
    if (around > most) { most = around; best = b; }
  }
  if (best < 0 || most < 6) return { h: hues(name).h, s: 62 };
  const s = Math.round(Math.min(88, Math.max(55, (sat[best] / bins[best]) * 100)));
  return { h: best * 10 + 5, s };
}

function hsl(r, g, b) {
  r /= 255; g /= 255; b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h;
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return [h * 60, s, l];
}

function pulse(x, s, name) {
  const k = s / 512;
  const { h, h2, r } = hues(name);
  const bg = x.createLinearGradient(0, 0, s, s);
  bg.addColorStop(0, `hsl(${h} 58% 30%)`);
  bg.addColorStop(1, `hsl(${h2} 62% 14%)`);
  x.fillStyle = bg;
  x.fillRect(0, 0, s, s);
  const lines = 22;
  const left = 64 * k, right = 448 * k, top = 200 * k, bottom = 430 * k;
  const step = (bottom - top) / lines;
  const points = 64;
  // A few peaks shared by all lines give the stack its shape; each line adds its own noise.
  const peaks = Array.from({ length: 2 + Math.floor(r() * 3) }, () => ({ at: 0.3 + r() * 0.4, width: 0.04 + r() * 0.08, height: 0.4 + r() * 0.6 }));
  for (let j = 0; j < lines; j++) {
    const base = top + j * step + step;
    const shift = peaks.map(() => (r() - 0.5) * 0.05);
    const gain = peaks.map(() => 0.55 + r() * 0.7);
    const waves = Array.from({ length: 3 }, (_, q) => ({ f: 6 + q * 7 + r() * 4, ph: r() * 6.28, a: 0.06 / (q + 1) }));
    const ys = [];
    for (let p = 0; p <= points; p++) {
      const t = p / points;
      let a = 0;
      peaks.forEach((pk, q) => (a += gain[q] * pk.height * Math.exp(-((t - pk.at - shift[q]) ** 2) / (2 * pk.width ** 2))));
      for (const wv of waves) a += wv.a * (1 + Math.sin(t * wv.f + wv.ph));
      a *= Math.exp(-((t - 0.5) ** 2) / 0.045);
      // Tall peaks level off below the initials and stay on the cover.
      a = 1.05 * Math.tanh(a / 1.05);
      ys.push(base - a * 80 * k);
    }
    // Each line hides the lines behind it.
    x.beginPath();
    x.moveTo(left, base);
    ys.forEach((y, p) => x.lineTo(left + ((right - left) * p) / points, y));
    x.lineTo(right, base + step * 3);
    x.lineTo(left, base + step * 3);
    x.closePath();
    const f = j / lines;
    x.fillStyle = `hsl(${h + (h2 - h) * f} 60% ${26 - f * 12}%)`;
    x.fill();
    x.beginPath();
    ys.forEach((y, p) => (p ? x.lineTo : x.moveTo).call(x, left + ((right - left) * p) / points, y));
    x.strokeStyle = `hsl(${h} 90% ${88 - f * 18}%)`;
    x.lineWidth = 2.2 * k;
    x.lineJoin = "round";
    x.stroke();
  }
  // The station's initials, top left, like a label on the cover.
  const initials = (name || "").trim().split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join("");
  if (!initials) return;
  x.fillStyle = `hsl(${h} 90% 92%)`;
  x.font = `800 ${88 * k}px Archivo, sans-serif`;
  x.textBaseline = "alphabetic";
  x.fillText(initials, 56 * k, 128 * k);
}

/** A small seeded random generator (mulberry32 over a string hash). */
function rng(seed) {
  let h = 1779033703 ^ seed.length;
  for (let i = 0; i < seed.length; i++) {
    h = Math.imul(h ^ seed.charCodeAt(i), 3432918353);
    h = (h << 13) | (h >>> 19);
  }
  let a = h >>> 0;
  return () => {
    a |= 0;
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

// What the browser engine does for Slopcast Studio: song tags, decoding any
// audio format it knows to PCM, WAV files, and the logo. (Loudness is
// measured by the app when it saves: radiopack's loudness.rs.)

/** The rate songs are saved at. */
export const RATE = 44100;

// ---------------------------------------------------------------- tags

const latin1 = new TextDecoder("latin1");
const utf8 = new TextDecoder("utf-8");

/** Title and artist from a file's tags, else from its name ("Artist - Title"). */
export function readTags(bytes, fileName) {
  const b = new Uint8Array(bytes);
  let tags = {};
  try {
    if (b[0] === 0x49 && b[1] === 0x44 && b[2] === 0x33) tags = id3(b);
    else if (ascii(b, 0, 4) === "fLaC") tags = flac(b);
    else if (ascii(b, 0, 4) === "OggS") tags = ogg(b);
    else if (ascii(b, 4, 8) === "ftyp") tags = mp4(b);
  } catch {
    tags = {};
  }
  const fromName = nameTags(fileName);
  return { title: clean(tags.title) || fromName.title, artist: clean(tags.artist) || fromName.artist };
}

function ascii(b, from, to) {
  return latin1.decode(b.subarray(from, to));
}

function clean(s) {
  return (s || "").replace(/\0/g, "").trim();
}

/** "01 - Artist - Title.mp3" -> artist, title. */
export function nameTags(fileName) {
  let stem = fileName.replace(/\.[^.]+$/, "").replace(/_/g, " ").trim();
  stem = stem.replace(/^\d{1,3}\s*[-.)]?\s+/, "");
  const parts = stem.split(" - ");
  if (parts.length >= 2) return { artist: parts[0].trim(), title: parts.slice(1).join(" - ").trim() };
  return { artist: "", title: stem };
}

function id3(b) {
  const major = b[3];
  const syncsafe = (i) => (b[i] << 21) | (b[i + 1] << 14) | (b[i + 2] << 7) | b[i + 3];
  const end = 10 + syncsafe(6);
  const out = {};
  let at = 10;
  if (b[5] & 0x40) at += major === 4 ? syncsafe(10) : 4 + ((b[10] << 24) | (b[11] << 16) | (b[12] << 8) | b[13]);
  while (at + 10 < end && b[at] !== 0) {
    const id = ascii(b, at, at + 4);
    const size = major === 4 ? syncsafe(at + 4) : (b[at + 4] << 24) | (b[at + 5] << 16) | (b[at + 6] << 8) | b[at + 7];
    if (size <= 0 || at + 10 + size > b.length) break;
    const data = b.subarray(at + 10, at + 10 + size);
    if (id === "TIT2") out.title = id3Text(data);
    if (id === "TPE1") out.artist = id3Text(data);
    at += 10 + size;
  }
  return out;
}

function id3Text(d) {
  const enc = d[0], body = d.subarray(1);
  if (enc === 0) return latin1.decode(body);
  if (enc === 3) return utf8.decode(body);
  if (enc === 2) return new TextDecoder("utf-16be").decode(body);
  const le = body[0] === 0xff && body[1] === 0xfe;
  return new TextDecoder(le ? "utf-16le" : "utf-16be").decode(body.subarray(2));
}

/** Vorbis comments (FLAC, Ogg Vorbis, Opus): "TITLE=...", "ARTIST=...", and
 *  a FLAC file's speakers when they are not the usual ones. */
function comments(b, at) {
  const dv = new DataView(b.buffer, b.byteOffset);
  const vendor = dv.getUint32(at, true);
  at += 4 + vendor;
  const n = dv.getUint32(at, true);
  at += 4;
  const out = {};
  for (let i = 0; i < n && at + 4 <= b.length; i++) {
    const len = dv.getUint32(at, true);
    const text = utf8.decode(b.subarray(at + 4, at + 4 + len));
    at += 4 + len;
    const eq = text.indexOf("=");
    const key = text.slice(0, eq).toUpperCase(), value = text.slice(eq + 1);
    if (key === "TITLE" && !out.title) out.title = value;
    if (key === "ARTIST" && !out.artist) out.artist = value;
    if (key === "WAVEFORMATEXTENSIBLE_CHANNEL_MASK") out.speakers = Number(value) || 0;
  }
  return out;
}

function flac(b) {
  let at = 4;
  for (;;) {
    const last = b[at] & 0x80, type = b[at] & 0x7f;
    const len = (b[at + 1] << 16) | (b[at + 2] << 8) | b[at + 3];
    if (type === 4) return comments(b, at + 4);
    if (last || at + 4 + len >= b.length) return {};
    at += 4 + len;
  }
}

function ogg(b) {
  const head = b.subarray(0, Math.min(b.length, 1 << 16));
  for (const [sig, skip] of [["\x03vorbis", 7], ["OpusTags", 8]]) {
    const i = latin1.decode(head).indexOf(sig);
    if (i >= 0) return comments(b, i + skip);
  }
  return {};
}

function mp4(b) {
  const text = latin1.decode(b.subarray(0, Math.min(b.length, 4 << 20)));
  const atom = (name) => {
    const i = text.indexOf(name);
    if (i < 0 || text.slice(i + 8, i + 12) !== "data") return "";
    const size = new DataView(b.buffer, b.byteOffset).getUint32(i + 4);
    return utf8.decode(b.subarray(i + 20, i + 4 + size));
  };
  return { title: atom("\xa9nam"), artist: atom("\xa9ART") };
}

// --------------------------------------------------------------- audio

/** Songs over this many seconds are not decoded here but by the app
 *  (convert.rs): decoded, an hour takes gigabytes, and the window goes black
 *  on a PC without them. */
export const LONG = 600;

/** A song's length in seconds from its header, without decoding it: null when
 *  the browser cannot play the file, Infinity when the file does not say. */
export function songLength(file) {
  return new Promise((done) => {
    const audio = new Audio(), url = URL.createObjectURL(file);
    const end = (seconds) => {
      audio.onloadedmetadata = audio.onerror = null;
      audio.removeAttribute("src");
      URL.revokeObjectURL(url);
      done(seconds);
    };
    audio.preload = "metadata";
    audio.onloadedmetadata = () => end(Number.isNaN(audio.duration) ? null : audio.duration);
    audio.onerror = () => end(null);
    audio.src = url;
  });
}

/** The file's audio, at RATE (the browser decodes MP3, AAC, Ogg, FLAC, WAV). */
export async function decode(bytes) {
  const ctx = new OfflineAudioContext(2, 1, RATE);
  return await ctx.decodeAudioData(bytes.slice(0));
}

/** The speakers a channel can be for, as bits, in the order the browser gives
 *  the channels (it is WAV's own numbering). */
const FL = 0x1, FR = 0x2, FC = 0x4, LFE = 0x8, BL = 0x10, BR = 0x20, FLC = 0x40, FRC = 0x80, BC = 0x100, SL = 0x200, SR = 0x400;

/** The speakers of a song that does not say, by how many channels it has. */
const USUAL = {
  4: FL | FR | BL | BR,
  5: FL | FR | FC | BL | BR,
  6: FL | FR | FC | LFE | BL | BR,
  7: FL | FR | FC | LFE | BC | SL | SR,
  8: FL | FR | FC | LFE | BL | BR | SL | SR,
};

/** What of each speaker goes to the left and to the right: the centre to both
 *  and the surrounds to their own side, 3 dB down. The bass channel (LFE) is
 *  left out, as is usual. */
const H = Math.SQRT1_2;
const SIDES = new Map([
  [FL, [1, 0]], [FR, [0, 1]], [FC, [H, H]], [LFE, [0, 0]], [BL, [H, 0]], [BR, [0, H]],
  [FLC, [H, 0]], [FRC, [0, H]], [BC, [0.5, 0.5]], [SL, [H, 0]], [SR, [0, H]],
]);

/** The speakers a song's file names, as bits, or 0 when it does not say. The
 *  browser only tells how many channels there are, and four can be two at the
 *  back or a centre and one at the back. (Ogg and Opus allow one way only.) */
export function speakers(bytes) {
  const b = new Uint8Array(bytes);
  try {
    if (ascii(b, 0, 4) === "RIFF") return wavSpeakers(b);
    if (ascii(b, 0, 4) === "fLaC") return flac(b).speakers || 0;
    if (ascii(b, 4, 8) === "ftyp") return mp4Speakers(b);
    if (b[0] === 0xff && (b[1] & 0xf6) === 0xf0) return adtsSpeakers(b);
  } catch {
    // A header cut short or not as expected: as if it did not say.
  }
  return 0;
}

function wavSpeakers(b) {
  const dv = new DataView(b.buffer, b.byteOffset, b.length);
  for (let at = 12; at + 8 <= b.length;) {
    const size = dv.getUint32(at + 4, true);
    if (ascii(b, at, at + 4) === "fmt ") return size >= 40 && dv.getUint16(at + 8, true) === 0xfffe ? dv.getUint32(at + 28, true) : 0;
    at += 8 + size + (size & 1);
  }
  return 0;
}

/** What is in each MP4 box called `name` between two places. */
function* boxes(b, from, to, name) {
  const dv = new DataView(b.buffer, b.byteOffset, b.length);
  for (let at = from; at + 8 <= to;) {
    let size = dv.getUint32(at), head = 8;
    if (size === 1) [size, head] = [Number(dv.getBigUint64(at + 8)), 16];
    if (size === 0) size = to - at;
    if (size < head) return;
    if (ascii(b, at + 4, at + 8) === name) yield [at + head, Math.min(at + size, to)];
    at += size;
  }
}

function mp4Speakers(b) {
  let found = [[0, b.length]];
  for (const name of ["moov", "trak", "mdia", "minf", "stbl", "stsd"]) found = found.flatMap(([from, to]) => [...boxes(b, from, to, name)]);
  for (const [from, to] of found) {
    const i = ascii(b, from, to).indexOf("esds");
    if (i < 0) continue;
    // Descriptors, one in the other: the stream (3), its decoder (4), and
    // what the decoder is told (5).
    let at = from + i + 8;
    for (const [tag, skip] of [[3, 3], [4, 13], [5, 0]]) {
      if (b[at++] !== tag) return 0;
      while (b[at++] & 0x80);
      at += skip;
    }
    return aacSpeakers(bitsOf(b, at));
  }
  return 0;
}

/** Reads `n` bits at a time, from a byte on. */
function bitsOf(b, byte) {
  let at = byte * 8;
  return (n) => {
    let v = 0;
    for (; n > 0; n--, at++) {
      if (at >> 3 >= b.length) throw new RangeError("the header ends early");
      v = v * 2 + ((b[at >> 3] >> (7 - (at & 7))) & 1);
    }
    return v;
  };
}

/** From AAC's AudioSpecificConfig. */
function aacSpeakers(bits) {
  const kind = () => { const k = bits(5); return k === 31 ? 32 + bits(6) : k; };
  const rate = () => { if (bits(4) === 15) bits(24); };
  const first = kind();
  rate();
  const config = bits(4);
  if (first === 5 || first === 29) { rate(); kind(); }
  if (config) return config === 4 ? FL | FR | FC | BC : 0;
  bits(1);
  if (bits(1)) bits(14);
  bits(1);
  return aacElements(bits);
}

/** From the header of a bare AAC file's first frame. */
function adtsSpeakers(b) {
  const config = ((b[2] & 1) << 2) | (b[3] >> 6);
  if (config) return config === 4 ? FL | FR | FC | BC : 0;
  const bits = bitsOf(b, b[1] & 1 ? 7 : 9);
  return bits(3) === 5 ? aacElements(bits) : 0;
}

/** From AAC's own list of channels (program_config_element): singles and pairs
 *  at the front, the sides and the back, and the bass. */
function aacElements(bits) {
  bits(10);
  const [front, side, back, bass] = [bits(4), bits(4), bits(4), bits(2)];
  bits(7);
  if (bits(1)) bits(4);
  if (bits(1)) bits(4);
  if (bits(1)) bits(3);
  let mask = 0;
  const add = (n, single, ...pairs) => {
    for (let i = 0; i < n; i++) {
      const bit = bits(1) ? pairs.shift() : single;
      // One too many for the place: no telling which speaker it is.
      if (!bit || mask & bit) throw new RangeError("not a layout we know");
      mask |= bit;
      bits(4);
    }
  };
  add(front, FC, FL | FR, FLC | FRC);
  add(side, 0, SL | SR);
  add(back, BC, BL | BR);
  return bass ? mask | LFE : mask;
}

/** What of each channel goes to the left and to the right. */
function shares(channels, named) {
  // Three: whatever the third is, a centre or the bass, both sides get it.
  if (channels === 3) return [[1, 0], [0, 1], [H, H]];
  for (const mask of [named, USUAL[channels]]) {
    const each = [...SIDES.keys()].filter((bit) => mask & bit);
    if (each.length === channels && each[0] === FL && each[1] === FR) return each.map((bit) => SIDES.get(bit));
  }
  return [[1, 0], [0, 1]];
}

/** Mixes a surround song down into its own front two channels, turned down as
 *  a whole when the sum would clip. */
function toStereo(audio, named, left, right) {
  const extra = shares(audio.numberOfChannels, named)
    .map(([l, r], i) => ({ l, r, from: audio.getChannelData(i) }))
    .filter(({ l, r }, i) => i > 1 && (l || r));
  let peak = 1;
  for (let i = 0; i < left.length; i++) {
    let a = left[i], b = right[i];
    for (const { l, r, from } of extra) {
      a += l * from[i];
      b += r * from[i];
    }
    left[i] = a;
    right[i] = b;
    peak = Math.max(peak, Math.abs(a), Math.abs(b));
  }
  if (peak > 1) {
    for (let i = 0; i < left.length; i++) {
      left[i] /= peak;
      right[i] /= peak;
    }
  }
}

/** A song file's bytes as a 16-bit stereo WAV file at RATE. */
export async function toWav(bytes) {
  return wav(await decode(bytes), speakers(bytes));
}

/** `audio` as a 16-bit stereo WAV file (a surround song is mixed down in
 *  place). `named`: the speakers its file names, from `speakers`. */
export function wav(audio, named = 0) {
  const frames = audio.length, channels = 2;
  const left = audio.getChannelData(0);
  const right = audio.numberOfChannels > 1 ? audio.getChannelData(1) : left;
  if (audio.numberOfChannels > 2) toStereo(audio, named, left, right);
  const data = frames * channels * 2;
  const out = new ArrayBuffer(44 + data);
  const v = new DataView(out);
  const str = (at, s) => [...s].forEach((ch, i) => v.setUint8(at + i, ch.charCodeAt(0)));
  str(0, "RIFF"); v.setUint32(4, 36 + data, true); str(8, "WAVE");
  str(12, "fmt "); v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, channels, true);
  v.setUint32(24, audio.sampleRate, true); v.setUint32(28, audio.sampleRate * channels * 2, true);
  v.setUint16(32, channels * 2, true); v.setUint16(34, 16, true);
  str(36, "data"); v.setUint32(40, data, true);
  const pcm = new Int16Array(out, 44);
  for (let i = 0; i < frames; i++) {
    pcm[i * 2] = Math.max(-1, Math.min(1, left[i])) * 32767;
    pcm[i * 2 + 1] = Math.max(-1, Math.min(1, right[i])) * 32767;
  }
  return new Uint8Array(out);
}

// ---------------------------------------------------------------- logo

/** The image file cropped to its centre square and scaled to 256 x 256, as PNG bytes and a preview URL. */
export async function logo(file) {
  const img = await createImageBitmap(file);
  const side = Math.min(img.width, img.height);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 256;
  const g = canvas.getContext("2d");
  g.imageSmoothingQuality = "high";
  g.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, 256, 256);
  const blob = await new Promise((ok) => canvas.toBlob(ok, "image/png"));
  return { bytes: new Uint8Array(await blob.arrayBuffer()), url: canvas.toDataURL("image/png") };
}

/** Seconds as m:ss. */
export function clock(seconds) {
  const s = Math.round(seconds || 0);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

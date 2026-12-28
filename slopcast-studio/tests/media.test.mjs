// Tests of ui/media.js: how a surround song is mixed down to stereo.
//
//   node --test tests/media.test.mjs
//
// songs/ holds tones of 0.05 s, one per channel, made with FFmpeg.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { speakers, wav } from "../ui/media.js";

const song = (name) => readFileSync(new URL(`songs/${name}`, import.meta.url));
const H = Math.SQRT1_2;
const FOUR = 0x107, THREE_ONE = 0xf, QUAD = 0x33, FOUR_ONE = 0x10f;

/** What the browser's decoder would give for these channels. */
function audio(...channels) {
  const data = channels.map((c) => Float32Array.from(c));
  return { numberOfChannels: data.length, length: data[0].length, sampleRate: 44100, getChannelData: (i) => data[i] };
}

/** The left and right a channel ends up in, for each of `n` channels: every
 *  one sounds alone, at 0.5, in a frame of its own. */
function mixed(n, named) {
  const each = Array.from({ length: n }, (_, c) => Array.from({ length: n }, (_, i) => (i === c ? 0.5 : 0)));
  const pcm = new Int16Array(wav(audio(...each), named).buffer, 44);
  return each.map((_, i) => [pcm[i * 2], pcm[i * 2 + 1]].map((v) => v / 32767 / 0.5));
}

function same(got, want) {
  assert.equal(got.length, want.length);
  got.forEach((g, i) => g.forEach((v, side) => assert.ok(Math.abs(v - want[i][side]) < 1e-3, `channel ${i}: ${g}, not ${want[i]}`)));
}

const L = [1, 0], R = [0, 1], C = [H, H], LEFT = [H, 0], RIGHT = [0, H], NONE = [0, 0], BACK = [0.5, 0.5];

test("the usual layouts, when the file does not say", () => {
  same(mixed(3), [L, R, C]);
  same(mixed(4), [L, R, LEFT, RIGHT]);
  same(mixed(5), [L, R, C, LEFT, RIGHT]);
  same(mixed(6), [L, R, C, NONE, LEFT, RIGHT]);
  same(mixed(7), [L, R, C, NONE, BACK, LEFT, RIGHT]);
  same(mixed(8), [L, R, C, NONE, LEFT, RIGHT, LEFT, RIGHT]);
});

test("the layout the file names", () => {
  same(mixed(4, FOUR), [L, R, C, BACK]);
  same(mixed(4, THREE_ONE), [L, R, C, NONE]);
  same(mixed(4, QUAD), [L, R, LEFT, RIGHT]);
  same(mixed(5, FOUR_ONE), [L, R, C, NONE, BACK]);
  same(mixed(6, 0x707), [L, R, C, BACK, LEFT, RIGHT]);
  same(mixed(7, 0x637), [L, R, C, LEFT, RIGHT, LEFT, RIGHT]);
});

test("a layout that cannot be the song's is not used", () => {
  same(mixed(4, 0x3f), [L, R, LEFT, RIGHT]);
  same(mixed(4, 0x3c), [L, R, LEFT, RIGHT]);
  same(mixed(3, 0xb), [L, R, C]);
  same(mixed(9), [L, R, ...Array(7).fill(NONE)]);
});

test("mono and stereo are left as they are, and too loud a sum is turned down", () => {
  const read = (a, named) => [...new Int16Array(wav(a, named).buffer, 44)];
  assert.deepEqual(read(audio([0.5, -1])), [16383, 16383, -32767, -32767]);
  assert.deepEqual(read(audio([0.5, 1], [-0.5, 0])), [16383, -16383, 32767, 0]);
  const loud = read(audio(...Array(6).fill([0.9, 0.09])));
  assert.ok(loud[0] >= 32766 && loud[1] >= 32766, `${loud}`);
  assert.ok(Math.abs(loud[2] / loud[0] - 0.1) < 1e-3, "the rest is turned down with it");
});

test("the layout is read from the file", () => {
  for (const ext of ["m4a", "aac", "wav", "flac"]) {
    // 4.0 in AAC is a number in the header; 3.1 is a list of channels.
    assert.equal(speakers(song(`4.0.${ext}`)), FOUR, ext);
    assert.equal(speakers(song(`3.1.${ext}`)), THREE_ONE, ext);
  }
  for (const ext of ["m4a", "aac", "wav"]) assert.equal(speakers(song(`quad.${ext}`)), QUAD, ext);
  assert.equal(speakers(song("4.1.flac")), FOUR_ONE);
});

test("a file cut short or of another kind says nothing, and does not throw", () => {
  for (const name of ["3.1.m4a", "3.1.aac", "3.1.wav", "3.1.flac"]) {
    const whole = song(name);
    for (let n = 0; n < Math.min(whole.length, 6000); n += 7) assert.ok([0, THREE_ONE].includes(speakers(whole.subarray(0, n))), `${name} at ${n}`);
  }
  assert.equal(speakers(new TextEncoder().encode("ID3 not a song at all")), 0);
});

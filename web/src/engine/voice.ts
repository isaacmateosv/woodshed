// Playback voices: what you hear when the lab plays a part with its own synth.
//
// The plucked-string models in synth.ts and strumsynth.ts are kept exactly as they are, because
// the analysis tests and the Rust port compare against them sample by sample. This layer takes
// their raw strings (tone: false) and gives them a body: two slightly detuned takes for the shimmer
// a real string has, an amp with asymmetric (valve-like) clipping at 2x oversampling, a speaker
// cabinet curve and a small room. Pure and deterministic, like the rest of the engine.
import { renderNotes, type RenderOptions } from './synth.ts';
import { renderStrums, type StrumEvent, type StrumRenderOptions } from './strumsynth.ts';
import { biquad, biquadEq } from './dsp.ts';
import type { Chord, Note, Tuning } from './types.ts';

/** Asymmetric soft clipper: the even harmonics of a valve stage, not the fizz of a plain tanh. */
function amp(x: Float32Array, gain: number, bias: number): void {
  const k = Math.tanh(gain * (1 + bias)), off = Math.tanh(gain * bias);
  let prev = 0, dc = 0, dcIn = 0;
  for (let i = 0; i < x.length; i++) {
    const cur = x[i];
    // 2x oversampling: the midpoint and the sample, then a two-tap average back down
    let acc = 0;
    for (const v of [(prev + cur) * 0.5, cur]) acc += (Math.tanh(gain * (v + bias)) - off) / k;
    prev = cur;
    const y = acc * 0.5;
    // remove the DC the bias leaves (one-pole high-pass at ~10 Hz)
    dc = 0.9986 * (dc + y - dcIn); dcIn = y;
    x[i] = dc;
  }
}

/** A small, dark room: four combs and two all-passes (Schroeder), mixed in lightly. */
function room(x: Float32Array, sr: number, mix: number): void {
  if (mix <= 0) return;
  const scale = sr / 44100;
  const combs = [1116, 1188, 1277, 1356].map(n => Math.round(n * scale * 0.6));
  const wet = new Float32Array(x.length);
  for (const n of combs) {
    const buf = new Float32Array(n);
    let j = 0, lp = 0;
    for (let i = 0; i < x.length; i++) {
      const y = buf[j];
      lp = y * 0.6 + lp * 0.4; // damping: highs die first, like a real room
      buf[j] = x[i] + lp * 0.72;
      wet[i] += y * 0.25;
      j = j + 1 === n ? 0 : j + 1;
    }
  }
  for (const n of [225, 556].map(n => Math.round(n * scale))) {
    const buf = new Float32Array(n);
    let j = 0;
    for (let i = 0; i < x.length; i++) {
      const b = buf[j], v = wet[i];
      buf[j] = v + b * 0.5;
      wet[i] = b - v * 0.5;
      j = j + 1 === n ? 0 : j + 1;
    }
  }
  for (let i = 0; i < x.length; i++) x[i] = x[i] * (1 - mix) + wet[i] * mix;
}

/** Light compression for the bass: an even level, the way a player's fingers and a DI give it. */
function compress(x: Float32Array, sr: number, thresh: number, ratio: number): void {
  const att = Math.exp(-1 / (0.005 * sr)), rel = Math.exp(-1 / (0.12 * sr));
  let env = 0;
  for (let i = 0; i < x.length; i++) {
    const a = Math.abs(x[i]);
    env = a > env ? att * env + (1 - att) * a : rel * env + (1 - rel) * a;
    if (env > thresh) x[i] *= Math.pow(env / thresh, 1 / ratio - 1);
  }
}

function mixInto(a: Float32Array, b: Float32Array, gb: number, delay = 0): void {
  for (let i = delay; i < a.length; i++) a[i] += gb * b[i - delay];
}

function normalise(x: Float32Array, gain: number): void {
  let pk = 0;
  for (let i = 0; i < x.length; i++) pk = Math.max(pk, Math.abs(x[i]));
  const k = gain / (pk || 1);
  for (let i = 0; i < x.length; i++) x[i] *= k;
}

function addClicks(x: Float32Array, clickTrack: Float32Array): void {
  for (let i = 0; i < Math.min(x.length, clickTrack.length); i++) x[i] += clickTrack[i];
}

function guitarTone(x: Float32Array, sr: number, drive: number): void {
  // pre-amp: tighten the lows and push the mids into the clipper, as a guitar amp does
  biquad(x, 'highpass', 90, sr);
  biquadEq(x, 'peak', 800, sr, 4, 0.8);
  amp(x, 1.5 + drive * 9, 0.18);
  // cabinet: a 12" speaker, a little thump, a presence lift, then a steep roll-off
  biquadEq(x, 'peak', 110, sr, 3, 1.1);
  biquadEq(x, 'peak', 2400, sr, 3.5, 1.2);
  biquadEq(x, 'peak', 420, sr, -2.5, 0.9);
  biquad(x, 'lowpass', 4800, sr, 0.9);
  biquad(x, 'lowpass', 5600, sr, 0.6);
  biquad(x, 'highpass', 75, sr);
}

function bassTone(x: Float32Array, sr: number): void {
  biquad(x, 'highpass', 32, sr);
  compress(x, sr, 0.25, 3);
  amp(x, 1.6, 0.08); // just warmth
  biquadEq(x, 'peak', 80, sr, 3, 0.9);    // body
  biquadEq(x, 'peak', 250, sr, -2, 1.0);  // less mud
  biquadEq(x, 'peak', 900, sr, 2.5, 1.2); // finger growl
  biquad(x, 'lowpass', 3500, sr, 0.7);
}

function resolvedSpan(notes: Note[], o: RenderOptions): { from: number; to: number } {
  return {
    from: o.from ?? (notes[0]?.t ?? 0),
    to: o.to ?? (notes.length ? Math.max(...notes.map(n => n.t + n.d)) + 0.3 : 0.5),
  };
}

/** A lead or bass line with an amp, a cabinet and a room. Same timeline and length as renderNotes. */
export function voiceNotes(notes: Note[], o: RenderOptions): Float32Array {
  const sr = o.sr, span = resolvedSpan(notes, o);
  const base: RenderOptions = { ...o, ...span, clicks: [], accent: [], tone: false, gain: 1 };
  const bass = o.instrument === 'bass';
  let out: Float32Array;
  if (bass) {
    // fingers, not a pick: pluck further from the bridge with a softer, darker attack
    out = renderNotes(notes, { ...base, pickPos: 0.24, scrape: 0.12, sustainDb: 9 });
    bassTone(out, sr);
    room(out, sr, 0.04);
  } else {
    out = renderNotes(notes, base);
    // the second take: a few cents sharp and a different pick noise; it sums into the shimmer of a
    // real string (its two planes of vibration) without sounding like a chorus pedal
    const take = renderNotes(notes, { ...base, detune: 4, seed: (o.seed ?? 12345) + 7, pickPos: 0.15 });
    mixInto(out, take, 0.55);
    guitarTone(out, sr, o.drive ?? 0.35);
    room(out, sr, 0.12);
  }
  normalise(out, o.gain ?? 0.6);
  if (o.clicks?.length) addClicks(out, renderNotes([], { ...o, ...span, tone: false }));
  return out;
}

/** Rhythm guitar, double-tracked the way records do it: two performances, panned in the mind. */
export function voiceStrums(chords: Chord[], strums: StrumEvent[], tuning: Tuning, o: StrumRenderOptions): Float32Array {
  const sr = o.sr;
  const base: StrumRenderOptions = { ...o, clicks: [], accent: [], tone: false, gain: 1 };
  const out = renderStrums(chords, strums, tuning, base);
  const second = renderStrums(chords, strums, tuning, { ...base, seed: (o.seed ?? 4242) + 101, detune: -5, pickPos: 0.17 });
  mixInto(out, second, 0.7, Math.round(0.011 * sr / (o.speed ?? 1)));
  guitarTone(out, sr, o.drive ?? 0.25);
  room(out, sr, 0.1);
  normalise(out, o.gain ?? 0.6);
  if (o.clicks?.length) {
    // the click track alone: no chords, so only the clicks are left after the normalise
    addClicks(out, renderStrums([], [], tuning, { ...o, to: o.to ?? (chords.length ? chords[chords.length - 1].t + chords[chords.length - 1].d : 1), tone: false }));
  }
  return out;
}

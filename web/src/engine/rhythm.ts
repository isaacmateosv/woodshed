// Rhythm: place notes on the beat grid, choose the simplest subdivision per beat, and name the
// rhythm with Takadimi syllables (a counting system used in conservatory ear training) plus
// food-word hooks for the most common beat patterns.

import type { BeatGrid, Note, RhythmCell } from './types.ts';

export function beatPosition(t: number, beats: number[]): number {
  const n = beats.length;
  if (n < 2) return t / 0.5;
  if (t <= beats[0]) return (t - beats[0]) / (beats[1] - beats[0]);
  if (t >= beats[n - 1]) return n - 1 + (t - beats[n - 1]) / (beats[n - 1] - beats[n - 2]);
  let lo = 0, hi = n - 1;
  while (hi - lo > 1) { const mid = (lo + hi) >> 1; if (beats[mid] <= t) lo = mid; else hi = mid; }
  return lo + (t - beats[lo]) / (beats[hi] - beats[lo]);
}

export interface Placed { beat: number; slot: number; sub: number; q: number; dur: number; }

const SUBS = [1, 2, 4, 3, 6, 8];
const TICKS = 24;

/** Quantise every note; returns one placement per note (same order). */
export function quantize(notes: Note[], grid: BeatGrid): Placed[] {
  const pos = notes.map(n => beatPosition(n.t, grid.beats));
  const ticks = pos.map(b => Math.round(b * TICKS));
  const byBeat = new Map<number, number[]>();
  ticks.forEach((T, i) => {
    const k = Math.floor(T / TICKS);
    if (!byBeat.has(k)) byBeat.set(k, []);
    byBeat.get(k)!.push(i);
  });
  const out: Placed[] = new Array(notes.length);
  for (const [k, idx] of byBeat) {
    let chosen = 8;
    for (const s of SUBS) {
      const slots = new Set<number>();
      let ok = true;
      for (const i of idx) {
        const f = pos[i] - k;
        const slot = Math.round(f * s);
        if (Math.abs(f - slot / s) > 0.075 || slot >= s || slots.has(slot)) { ok = false; break; }
        slots.add(slot);
      }
      if (ok) { chosen = s; break; }
    }
    for (const i of idx) {
      const f = pos[i] - k;
      const slot = Math.min(chosen - 1, Math.max(0, Math.round(f * chosen)));
      out[i] = { beat: k, slot, sub: chosen, q: k + slot / chosen, dur: 0 };
    }
  }
  // durations: to the next onset, or to the note's own end when a rest follows
  for (let i = 0; i < notes.length; i++) {
    const endB = beatPosition(notes[i].t + notes[i].d, grid.beats);
    const own = Math.max(1 / out[i].sub, Math.round((endB - out[i].q) * out[i].sub) / out[i].sub);
    const next = i + 1 < notes.length ? out[i + 1].q - out[i].q : Infinity;
    out[i].dur = +Math.min(next, next - own > 0.24 ? own : next, 8).toFixed(3);
    if (!Number.isFinite(out[i].dur)) out[i].dur = own;
  }
  return out;
}

const SYL: Record<number, string[]> = {
  1: ['ta'],
  2: ['ta', 'di'],
  3: ['ta', 'ki', 'da'],
  4: ['ta', 'ka', 'di', 'mi'],
  6: ['ta', 'va', 'ki', 'di', 'da', 'ma'],
  8: ['ta', 'ka', 'di', 'mi', 'ta', 'ka', 'di', 'mi'],
};

const WORDS: Record<string, string> = {
  '1:1': 'Tea',
  '2:11': 'Cof-fee',
  '3:111': 'Straw-ber-ry',
  '4:1111': 'Wa-ter-mel-on',
  '6:111111': 'Straw-ber-ry straw-ber-ry',
  '4:1011': 'Tea, wa-ter',
  '4:1101': 'Wa-ter, tea',
};

/** Rhythm cells for a run of notes (indices are positions within `idx`). */
export function rhythmCells(placed: Placed[], idx: number[]): RhythmCell[] {
  const cells = new Map<number, RhythmCell>();
  idx.forEach((ni, local) => {
    const p = placed[ni];
    if (!p) return;
    let c = cells.get(p.beat);
    if (!c) {
      c = { beat: p.beat, sub: p.sub, slots: new Array(p.sub).fill(null), syllables: '' };
      cells.set(p.beat, c);
    }
    if (c.sub === p.sub) c.slots[p.slot] = local;
  });
  const list = [...cells.values()].sort((a, b) => a.beat - b.beat);
  // fill beats in between (held notes / rests) so the rhythm reads continuously
  const full: RhythmCell[] = [];
  for (let i = 0; i < list.length; i++) {
    full.push(list[i]);
    const next = list[i + 1];
    if (next) for (let b = list[i].beat + 1; b < next.beat && full.length < 64; b++) full.push({ beat: b, sub: 1, slots: [null], syllables: '' });
  }
  for (const c of full) {
    const syl = SYL[c.sub] ?? SYL[4];
    c.syllables = c.slots.map((s, i) => (s === null ? '·' : syl[i])).join(' ');
    const key = `${c.sub}:${c.slots.map(s => (s === null ? 0 : 1)).join('')}`;
    if (WORDS[key]) c.word = WORDS[key];
  }
  return full;
}

/** Share of beats felt in threes (triplets/sextuplets) — "straight" vs "triplet" feel. */
export function tripletShare(placed: Placed[]): number {
  const beats = new Map<number, number>();
  placed.forEach(p => p && beats.set(p.beat, p.sub));
  const subs = [...beats.values()].filter(s => s > 1);
  if (!subs.length) return 0;
  return subs.filter(s => s === 3 || s === 6).length / subs.length;
}

export const SUB_NAMES: Record<number, string> = {
  1: 'quarter notes', 2: '8th notes', 3: '8th-note triplets', 4: '16th notes', 6: '16th-note sextuplets', 8: '32nd notes',
};

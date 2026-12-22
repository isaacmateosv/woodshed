// Exports: plain-text tab and chord charts (for Copy), Standard MIDI files, and the analysis as
// JSON (re-importable). Pure functions.

import type { ChordLesson } from '../engine/chordlesson.ts';
import { chordShape, shapePitches } from '../engine/chordshapes.ts';
import { stringLabels } from '../engine/fretboard.ts';
import { beatPosition } from '../engine/rhythm.ts';
import type { BeatGrid, Note, Transcription, Tuning } from '../engine/types.ts';

/** ASCII tab, one system per ~70 columns, bar lines from the beat grid. */
export function asciiTab(notes: Note[], tuning: Tuning, grid: BeatGrid, title = ''): string {
  const S = tuning.strings.length;
  const labels = stringLabels(tuning); // high string first
  const rows: string[][] = Array.from({ length: S }, () => []);
  const bpb = grid.beatsPerBar || 4;
  let lastBar = -1;
  const push = (cells: string[]) => { const w = Math.max(...cells.map(c => c.length)); cells.forEach((c, i) => rows[i].push(c.padEnd(w, '-'))); };
  notes.forEach((n, i) => {
    if (n.str === undefined || n.fret === undefined) return;
    const pos = beatPosition(n.t, grid.beats) - grid.downbeat;
    const bar = Math.floor(pos / bpb + 1e-6);
    if (bar !== lastBar && lastBar >= 0) push(new Array(S).fill('|'));
    lastBar = bar;
    const prev = notes[i - 1];
    let tok = '';
    if (n.art === 'hammer') tok += 'h';
    else if (n.art === 'pull') tok += 'p';
    else if (n.art === 'tap') tok += 't';
    else if (n.art === 'slide') tok += prev && prev.p > n.p ? '\\' : '/';
    else if (n.slideIn) tok += n.slideIn === 'below' ? '/' : '\\';
    tok += n.harm ? `<${n.fret}>` : String(n.fret);
    if (n.bend) {
      const b = Math.round(n.bend * 2) / 2;
      tok = (n.prebend ? tok + 'pb' : tok + 'b') + (n.fret + Math.round(b));
      if (n.release) tok += 'r' + n.fret;
    }
    if (n.vib) tok += '~';
    if (n.slideOut) tok += n.slideOut === 'down' ? '\\' : '/';
    if (n.dive) tok += 'dv';
    const cells = new Array(S).fill('-');
    cells[S - 1 - n.str] = tok;
    push(cells.map(c => c + '-'));
  });
  // wrap into systems
  const width = 70, out: string[] = [];
  if (title) out.push(title, '');
  let col = 0;
  while (col < rows[0].length) {
    let end = col, w = 0;
    while (end < rows[0].length && w + rows[0][end].length <= width) { w += rows[0][end].length; end++; }
    if (end === col) end = col + 1;
    for (let s = 0; s < S; s++) out.push(labels[s].padEnd(2, ' ') + '|-' + rows[s].slice(col, end).join('') + '|');
    out.push('');
    col = end;
  }
  out.push('h hammer-on  p pull-off  t tap  / \\ slide  b bend (to fret)  r release  pb pre-bend  ~ vibrato  <n> harmonic  dv whammy dive');
  return out.join('\n');
}

export function chartText(L: ChordLesson, numerals: boolean, title = ''): string {
  const out: string[] = [];
  if (title) out.push(title);
  out.push(`Key: ${L.key.name} · ${Math.round(L.grid.bpm)} BPM${L.capo ? ` · capo idea: fret ${L.capo.fret}` : ''}`, '');
  for (const line of L.lines) {
    const cells = line.bars.map(b => L.bars[b].slots.map(s => (numerals ? s.numeral : s.chord)).join(' ')).map(c => ` ${c.padEnd(9)}`);
    out.push(`${line.label}  |${cells.join('|')}|`);
  }
  if (L.strum[0]) out.push('', 'Strum: ' + L.strum[0].slots.map(x => x || '·').join(' ') + '   (' + L.strum[0].count.join(' ') + ')');
  return out.join('\n');
}

// ---------- MIDI ----------
const vlq = (n: number) => { const b = [n & 0x7f]; while ((n >>= 7)) b.unshift((n & 0x7f) | 0x80); return b; };
const u32 = (n: number) => [(n >>> 24) & 255, (n >>> 16) & 255, (n >>> 8) & 255, n & 255];

/** Standard MIDI file (format 0, 480 ticks per beat) on the detected beat grid. */
export function midiFile(tr: Transcription, tuning: Tuning): Uint8Array {
  const PPQ = 480, beats = tr.grid.beats;
  const tick = (t: number) => Math.max(0, Math.round((beatPosition(t, beats) - (beats.length ? 0 : 0)) * PPQ));
  const ev: { t: number; d: number[] }[] = [];
  const part = tr.settings.part ?? 'lead';
  const program = part === 'bass' ? 33 : part === 'rhythm' ? 25 : 30;
  if (part === 'rhythm') {
    for (const c of tr.chords ?? []) {
      if (c.q === 'N') continue;
      const sh = chordShape(c.root, c.q, tuning);
      const ps = sh ? shapePitches(sh, tuning).filter((p): p is number => p !== null) : [48 + c.root];
      const a = tick(c.t), b = Math.max(a + 1, tick(c.t + c.d) - 1);
      for (const p of ps) { ev.push({ t: a, d: [0x90, p, 80] }); ev.push({ t: b, d: [0x80, p, 0] }); }
    }
  } else {
    for (const n of tr.notes) {
      const a = tick(n.t), b = Math.max(a + 1, tick(n.t + n.d));
      const v = Math.max(20, Math.min(127, Math.round(40 + n.vel * 80)));
      ev.push({ t: a, d: [0x90, n.p, v] });
      ev.push({ t: b, d: [0x80, n.p, 0] });
    }
  }
  ev.sort((x, y) => x.t - y.t || (x.d[0] === 0x80 ? -1 : 1));
  const usPerBeat = Math.round(60e6 / Math.max(20, tr.grid.bpm));
  const track: number[] = [0, 0xff, 0x51, 3, (usPerBeat >> 16) & 255, (usPerBeat >> 8) & 255, usPerBeat & 255, 0, 0xc0, program];
  let last = 0;
  for (const e of ev) { track.push(...vlq(e.t - last), ...e.d); last = e.t; }
  track.push(0, 0xff, 0x2f, 0);
  return new Uint8Array([0x4d, 0x54, 0x68, 0x64, ...u32(6), 0, 0, 0, 1, (PPQ >> 8) & 255, PPQ & 255, 0x4d, 0x54, 0x72, 0x6b, ...u32(track.length), ...track]);
}

export const safeName = (s: string) => (s.replace(/[^\w\- ]+/g, '').trim().replace(/\s+/g, '-').slice(0, 60) || 'woodshed');

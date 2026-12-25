// Fretboard: tunings, fingering optimisation (Viterbi over string/fret candidates), boxes.

import type { Note, Tuning } from './types.ts';

export const TUNINGS: Tuning[] = [
  { id: 'std', name: 'Standard E', strings: [40, 45, 50, 55, 59, 64] },
  { id: 'eb', name: 'Half step down (E♭)', strings: [39, 44, 49, 54, 58, 63] },
  { id: 'd', name: 'Whole step down (D)', strings: [38, 43, 48, 53, 57, 62] },
  { id: 'dropd', name: 'Drop D', strings: [38, 45, 50, 55, 59, 64] },
  { id: 'dropc', name: 'Drop C', strings: [36, 43, 48, 53, 57, 62] },
  { id: '7std', name: '7-string, standard B', strings: [35, 40, 45, 50, 55, 59, 64] },
  { id: '7dropa', name: '7-string, drop A', strings: [33, 40, 45, 50, 55, 59, 64] },
  { id: 'bass', name: 'Bass, standard E', strings: [28, 33, 38, 43] },
  { id: 'basseb', name: 'Bass, half step down', strings: [27, 32, 37, 42] },
  { id: 'bass5', name: 'Bass, 5-string', strings: [23, 28, 33, 38, 43] },
  { id: 'bass6', name: 'Bass, 6-string', strings: [23, 28, 33, 38, 43, 48] },
];
export const FRETS = 24;
export const tuningById = (id: string) => TUNINGS.find(t => t.id === id) ?? TUNINGS[0];

const SHARP_LETTERS = ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B'];
const FLAT_LETTERS = ['C', 'D♭', 'D', 'E♭', 'E', 'F', 'G♭', 'G', 'A♭', 'A', 'B♭', 'B'];
/** Tab line labels, high string first (as tab is printed). */
export function stringLabels(t: Tuning): string[] {
  const top = t.strings.length - 1;
  const flats = t.strings.some(p => [1, 3, 6, 8, 10].includes(((p % 12) + 12) % 12));
  return t.strings.map((p, i) => {
    const name = (flats ? FLAT_LETTERS : SHARP_LETTERS)[((p % 12) + 12) % 12];
    return i === top && t.strings.length >= 6 && !t.id.startsWith('bass') ? name.toLowerCase() : name;
  }).reverse();
}

interface Cand { s: number; f: number; harm: boolean; }

function candidates(n: Note, t: Tuning): Cand[] {
  if (n.locked && n.str !== undefined && t.strings[n.str] !== undefined && n.fret !== undefined && n.fret >= 0 && n.fret <= FRETS) return [{ s: n.str, f: n.fret, harm: !!n.harm }];
  const out: Cand[] = [];
  const add = (p: number, harm: boolean) => {
    t.strings.forEach((o, s) => { const f = p - o; if (f >= 0 && f <= FRETS) out.push({ s, f, harm }); });
  };
  add(n.p, false);
  if (!out.length) {
    const top = t.strings[t.strings.length - 1] + FRETS;
    if (n.p > top) for (const k of [12, 19, 24, 28]) { add(n.p - k, true); if (out.length) break; }
    else for (let up = 12; up <= 48 && !out.length; up += 12) add(n.p + up, false);
  }
  if (!out.length) out.push({ s: 0, f: 0, harm: false });
  if ((n.bend || n.vib?.kind === 'finger' || n.slideIn || n.slideOut || n.art === 'tap') && out.some(c => c.f > 0))
    return out.filter(c => c.f > 0);
  return out;
}

interface State extends Cand { pos: number; finger: number }
const impossible = 1e4;
const reach = (pos: number, bass: boolean) => pos <= (bass ? 5 : 4) ? 4 : pos <= 11 ? 5 : 6;
const shiftTime = (distance: number) => 0.05 + 0.012 * distance;
const usualFinger = (up: number, pos: number, bass: boolean) =>
  bass && pos <= 5 && up === 2 ? 4 : Math.min(up + 1, 4);

function states(n: Note, t: Tuning, bass: boolean): State[] {
  const out: State[] = [];
  for (const c of candidates(n, t)) {
    if (c.f === 0 || n.art === 'tap') {
      for (let pos = 1; pos <= FRETS; pos++) out.push({ ...c, pos, finger: 0 });
      continue;
    }
    for (let pos = Math.max(1, c.f - 6); pos <= c.f; pos++) {
      const up = c.f - pos;
      if (up > reach(pos, bass)) continue;
      out.push({ ...c, pos, finger: usualFinger(up, pos, bass) });
      if (!bass && (up === 2 || up === 3)) out.push({ ...c, pos, finger: up });
    }
  }
  return out;
}

const connectedArt = (n: Note) => ['hammer', 'pull', 'slide', 'legato'].includes(n.art);
function holds(a: Note, x: State, b: Note, y: State): boolean {
  if (!connectedArt(b)) return true;
  if (b.t - (a.t + a.d) >= 0.06 || b.t - a.t < 0.03 || x.harm || y.harm || x.s !== y.s || x.f === y.f) return false;
  if (b.art === 'slide') return x.finger !== 0 && x.finger === y.finger && y.pos - x.pos === y.f - x.f;
  const up = y.f > x.f;
  if ((up && b.art === 'pull') || (!up && b.art === 'hammer')) return false;
  if (a.art === 'tap') return !up;
  return !x.f || !y.f || (x.pos === y.pos && Math.sign(x.finger - y.finger) === Math.sign(x.f - y.f));
}

/** Same joint choice of string, position and finger as woodshed-core/src/fretboard.rs. */
export function assignFingering(notes: Note[], t: Tuning): void {
  if (!notes.length) return;
  const bass = t.id.startsWith('bass') || t.strings[t.strings.length - 1] < 55;
  const choices = notes.map(n => states(n, t, bass));
  const nearBend = notes.map((n, i) => !bass && notes.slice(Math.max(0, i - 4), i + 5)
    .some(b => b.bend && b.t - (n.t + n.d) < 0.75 && n.t - (b.t + b.d) < 0.75));
  const unary = (i: number, c: State) => {
    const n = notes[i];
    let u = 0.04 * Math.max(0, c.f - 19) + 1.5 * Math.max(0, c.f - (bass ? 21 : 22));
    // Bass lines live in the first frets, guitar solos above them.
    if (bass) u += 0.04 * Math.max(0, c.f - 4);
    else if (c.f) u += 0.012 * Math.max(0, c.f - 4) + 0.04 * Math.max(0, 5 - c.f);
    if (n.art === 'tap') u += 0.15 * (t.strings.length - 1 - c.s);
    if (!c.f) u += nearBend[i] ? 0.45 : 0.3;
    if (c.harm) u += 0.3;
    if (c.finger) {
      if (nearBend[i] && c.finger === 4 && !n.locked) u += 0.22;
      const up = c.f - c.pos;
      u += 0.012 * up + 0.24 * Math.max(0, up - (bass && c.pos <= 5 ? 2 : 3)) ** 2;
      if (c.finger !== usualFinger(up, c.pos, bass)) u += 0.09;
      if (n.bend && !bass) {
        u += [0, 0.85, 0.32, 0, 0.48][c.finger];
        if (c.s + 3 < t.strings.length) u += 0.6;
        if (c.f < 4) u += 0.35;
      }
    }
    return u;
  };
  const pair = (a: Note, x: State, b: Note, y: State) => {
    const ioi = b.t - a.t, rest = b.t - (a.t + a.d), shift = Math.abs(y.pos - x.pos);
    const ds = Math.abs(y.s - x.s), strings = 0.08 * ds + 0.12 * Math.max(0, ds - 1);
    if (ioi < 0.03) {
      if (!ds || shift || (x.finger && x.finger === y.finger && x.f !== y.f)) return impossible;
      return strings;
    }
    const connected = holds(a, x, b, y), slide = connected && b.art === 'slide';
    // A broken tie is weak evidence, a glide or the pull-off after a tap is not.
    let cost = connected ? 0 : b.art === 'slide' || a.art === 'tap' ? 2 : 0.6;
    cost += b.art === 'tap' || a.art === 'tap' ? (ds ? 0.5 : 0) : strings;
    if (x.finger && y.finger && rest < 0.15 && !slide) {
      if (!ds && x.f === y.f && x.harm === y.harm) {
        if (x.finger !== y.finger) cost += 0.65;
      } else if (x.finger === y.finger) {
        cost += x.f === y.f && !a.bend ? 0.05 * ds : 0.45;
      } else if (!shift && x.f !== y.f) {
        if (Math.abs(x.f - y.f) > Math.abs(x.finger - y.finger) && Math.min(x.finger, y.finger) >= 3) cost += 0.35;
        if (Math.sign(x.finger - y.finger) !== Math.sign(x.f - y.f)) cost += 0.8;
      }
    }
    if (shift) {
      const need = x.finger && y.finger ? Math.abs(x.f - y.f) - reach(Math.min(x.f, y.f), bass) : 0;
      if (!slide && ioi < shiftTime(Math.max(shift, need))) return cost + impossible;
      let move = 0.7 + 0.1 * shift;
      if (slide) move *= 0.3;
      else if (rest > 0.25) move *= 0.15;
      else if (x.finger) move += 0.65 * Math.max(0, Math.min(1, (shiftTime(shift) - Math.max(0, rest)) / ioi));
      cost += move;
    }
    return cost;
  };
  let dist = choices[0].map(c => unary(0, c));
  const back: number[][] = [[]];
  for (let i = 1; i < notes.length; i++) {
    const row: number[] = [];
    dist = choices[i].map(y => {
      let best = Infinity, arg = 0;
      choices[i - 1].forEach((x, j) => {
        const v = dist[j] + pair(notes[i - 1], x, notes[i], y);
        if (v < best) { best = v; arg = j; }
      });
      row.push(arg);
      return best + unary(i, y);
    });
    back.push(row);
  }
  let k = dist.indexOf(Math.min(...dist));
  const path: State[] = [];
  for (let i = notes.length - 1; i >= 0; i--) {
    path[i] = choices[i][k];
    k = back[i][k];
  }
  notes.forEach((n, i) => {
    const c = path[i];
    if (!n.locked && connectedArt(n)) {
      if (!i || !holds(notes[i - 1], path[i - 1], n, c)) n.art = 'pick';
      else if (n.art === 'legato') n.art = c.f > path[i - 1].f ? 'hammer' : 'pull';
    }
    n.str = c.s; n.fret = c.f;
    if (c.harm) n.harm = true; else delete n.harm;
    // These belong to the current lesson, never to saved user edits.
    Object.defineProperties(n, {
      hand: { configurable: true, value: c.finger ? c.pos : undefined },
      finger: { configurable: true, value: c.finger || undefined },
    });
  });
}

/** Minor-pentatonic box (1..5) that holds a set of fretted positions, or undefined. Box 1 starts
 * on the root on the low string, box 2 on the ♭3, box 3 on the 4, box 4 on the 5, box 5 on the ♭7;
 * each spans about four frets. The box whose window holds most of the notes wins; ties go to the
 * box whose core (start to start + 3) the notes sit in most snugly. */
export function pentatonicBox(positions: { s: number; f: number }[], minorTonic: number, t: Tuning): { box: number; start: number } | undefined {
  const fretted = positions.filter(p => p.f > 0);
  if (!fretted.length) return undefined;
  const root = (((minorTonic - t.strings[0]) % 12) + 12) % 12;
  const steps = [0, 3, 5, 7, 10];
  let best: { box: number; start: number } | undefined, bestScore = -Infinity, bestIn = 0;
  steps.forEach((st, i) => {
    for (const base of [-12, 0, 12, 24]) {
      const start = root + st + base;
      if (start < -2 || start > FRETS) continue;
      let inside = 0, off = 0;
      for (const p of fretted) {
        if (p.f >= start - 1 && p.f <= start + 4) inside++;
        off += p.f < start ? start - p.f : p.f > start + 3 ? p.f - start - 3 : 0;
      }
      const score = inside * 10 - off;
      if (score > bestScore) { bestScore = score; bestIn = inside; best = { box: i + 1, start }; }
    }
  });
  return best && bestIn >= 0.6 * fretted.length ? best : undefined;
}

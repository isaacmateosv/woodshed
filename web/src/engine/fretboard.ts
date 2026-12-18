// Fretboard: tunings, fingering optimisation (Viterbi over string/fret candidates), boxes.

import type { Note, Tuning } from './types.ts';

export const TUNINGS: Tuning[] = [
  { id: 'std', name: 'Standard E', strings: [40, 45, 50, 55, 59, 64] },
  { id: 'eb', name: 'Half step down (E♭)', strings: [39, 44, 49, 54, 58, 63] },
  { id: 'd', name: 'Whole step down (D)', strings: [38, 43, 48, 53, 57, 62] },
  { id: 'dropd', name: 'Drop D', strings: [38, 45, 50, 55, 59, 64] },
  { id: 'dropc', name: 'Drop C', strings: [36, 43, 48, 53, 57, 62] },
  { id: 'bass', name: 'Bass, standard E', strings: [28, 33, 38, 43] },
  { id: 'basseb', name: 'Bass, half step down', strings: [27, 32, 37, 42] },
  { id: 'bass5', name: 'Bass, 5-string', strings: [23, 28, 33, 38, 43] },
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
    return i === top && t.strings.length === 6 ? name.toLowerCase() : name;
  }).reverse();
}

interface Cand { s: number; f: number; harm: boolean; }

function candidates(n: Note, t: Tuning): Cand[] {
  if (n.locked && n.str !== undefined && n.fret !== undefined) return [{ s: n.str, f: n.fret, harm: !!n.harm }];
  const out: Cand[] = [];
  const add = (p: number, harm: boolean) => {
    t.strings.forEach((o, s) => { const f = p - o; if (f >= 0 && f <= FRETS) out.push({ s, f, harm }); });
  };
  add(n.p, false);
  if (!out.length) {
    const top = t.strings[t.strings.length - 1] + FRETS;
    if (n.p > top) for (const k of [12, 19, 24, 28]) { add(n.p - k, true); if (out.length) break; }
    else add(n.p + 12, false);
  }
  return out;
}

const legatoArt = (n: Note) => n.art === 'hammer' || n.art === 'pull' || n.art === 'tap' || n.art === 'slide' || n.art === 'legato';

/** Assign strings and frets minimising hand movement, honouring legato/tap/slide physics. */
export function assignFingering(notes: Note[], t: Tuning): void {
  if (!notes.length) return;
  const C = notes.map(n => candidates(n, t));
  const top = t.strings.length - 1;
  const unary = (n: Note, c: Cand) => {
    // lower positions win ties; taps live on the top strings in practice
    let u = 0.012 * Math.max(0, c.f - 4);
    if (n.art === 'tap') u += 0.15 * (top - c.s);
    if (c.f === 0) u += n.vib || n.bend || n.trem ? 0.8 : 0.15;
    if (n.bend && c.s <= 1 && t.strings.length >= 6) u += 0.6;
    if (c.f > 19) u += 0.04 * (c.f - 19);
    if (c.harm) u += 0.3;
    return u;
  };
  const pair = (a: Note, ca: Cand, b: Note, cb: Cand) => {
    const ioi = b.t - a.t;
    let cost = 0;
    const legato = legatoArt(b) && b.t - (a.t + a.d) < 0.06;
    if (legato && ca.s !== cb.s) cost += 5;
    if (b.art === 'tap' || a.art === 'tap') return cost + (ca.s !== cb.s ? 0.5 : 0);
    const rest = b.t - (a.t + a.d);
    if (ca.f > 0 && cb.f > 0) {
      const d = Math.abs(cb.f - ca.f);
      let move = d <= 3 ? 0.1 * d : 0.3 + 0.45 * (d - 3);
      if (b.art === 'slide') move *= 0.3; // slides are moves by definition
      if (ioi < 0.12) move *= 1.5;
      if (rest > 0.25) move *= 0.15;      // the hand can travel during a rest
      cost += move;
    } else if (ca.f === 0 && cb.f === 0) cost += 0;
    else cost += 0.1;
    const ds = Math.abs(cb.s - ca.s);
    cost += 0.08 * ds + (ds > 1 ? 0.12 * (ds - 1) : 0);
    if ((b.art === 'hammer' || b.art === 'pull') && Math.abs(cb.f - ca.f) > 5) cost += 1.5;
    return cost;
  };
  // Viterbi
  let D = C[0].map(c => unary(notes[0], c));
  const back: number[][] = [C[0].map(() => -1)];
  for (let i = 1; i < notes.length; i++) {
    const nd: number[] = [], bk: number[] = [];
    for (const cb of C[i]) {
      let best = Infinity, arg = 0;
      C[i - 1].forEach((ca, j) => {
        const v = D[j] + pair(notes[i - 1], ca, notes[i], cb);
        if (v < best) { best = v; arg = j; }
      });
      nd.push(best + unary(notes[i], cb));
      bk.push(arg);
    }
    D = nd; back.push(bk);
  }
  let k = D.indexOf(Math.min(...D));
  for (let i = notes.length - 1; i >= 0; i--) {
    const c = C[i][k];
    notes[i].str = c.s;
    notes[i].fret = c.f;
    if (c.harm) notes[i].harm = true; else delete notes[i].harm;
    k = back[i][k];
  }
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

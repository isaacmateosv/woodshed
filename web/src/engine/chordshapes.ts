// Guitar chord voicings: what to finger for a recognised chord, for diagrams, play-along audio
// and change drills. Open shapes first (what most players learn first), then movable E-form and
// A-form barre shapes; power chords on the 6th or 5th string; drop tunings use partial shapes
// and one-finger power chords. Shapes are written for standard tuning and shifted for the player's tuning.

import type { ChordQuality, Tuning } from './types.ts';

export interface Shape {
  frets: (number | null)[];    // per string, low -> high; null = muted
  fingers: (number | null)[];  // 1..4 per string; 0 / null = open or muted
  barre?: { fret: number; from: number; to: number }; // string indexes, low -> high
  form: string;                // "open", "E-form barre", ...
  shapeRoot: number;           // pitch class of the shape's name in standard tuning
}

type Tpl = { frets: (number | null)[]; fingers: (number | null)[] };
const X = null;

// open chords in standard tuning, keyed "pc:quality"
const OPEN: Record<string, Tpl> = {
  '0:maj': { frets: [X, 3, 2, 0, 1, 0], fingers: [X, 3, 2, 0, 1, 0] },
  '9:maj': { frets: [X, 0, 2, 2, 2, 0], fingers: [X, 0, 1, 2, 3, 0] },
  '7:maj': { frets: [3, 2, 0, 0, 0, 3], fingers: [2, 1, 0, 0, 0, 3] },
  '4:maj': { frets: [0, 2, 2, 1, 0, 0], fingers: [0, 2, 3, 1, 0, 0] },
  '2:maj': { frets: [X, X, 0, 2, 3, 2], fingers: [X, X, 0, 1, 3, 2] },
  '9:min': { frets: [X, 0, 2, 2, 1, 0], fingers: [X, 0, 2, 3, 1, 0] },
  '4:min': { frets: [0, 2, 2, 0, 0, 0], fingers: [0, 2, 3, 0, 0, 0] },
  '2:min': { frets: [X, X, 0, 2, 3, 1], fingers: [X, X, 0, 2, 3, 1] },
  '9:7': { frets: [X, 0, 2, 0, 2, 0], fingers: [X, 0, 2, 0, 3, 0] },
  '4:7': { frets: [0, 2, 0, 1, 0, 0], fingers: [0, 2, 0, 1, 0, 0] },
  '2:7': { frets: [X, X, 0, 2, 1, 2], fingers: [X, X, 0, 2, 1, 3] },
  '7:7': { frets: [3, 2, 0, 0, 0, 1], fingers: [3, 2, 0, 0, 0, 1] },
  '0:7': { frets: [X, 3, 2, 3, 1, 0], fingers: [X, 3, 2, 4, 1, 0] },
  '11:7': { frets: [X, 2, 1, 2, 0, 2], fingers: [X, 2, 1, 3, 0, 4] },
  '9:m7': { frets: [X, 0, 2, 0, 1, 0], fingers: [X, 0, 2, 0, 1, 0] },
  '4:m7': { frets: [0, 2, 0, 0, 0, 0], fingers: [0, 2, 0, 0, 0, 0] },
  '2:m7': { frets: [X, X, 0, 2, 1, 1], fingers: [X, X, 0, 2, 1, 1] },
  '0:maj7': { frets: [X, 3, 2, 0, 0, 0], fingers: [X, 3, 2, 0, 0, 0] },
  '9:maj7': { frets: [X, 0, 2, 1, 2, 0], fingers: [X, 0, 2, 1, 3, 0] },
  '2:maj7': { frets: [X, X, 0, 2, 2, 2], fingers: [X, X, 0, 1, 1, 1] },
  '5:maj7': { frets: [X, X, 3, 2, 1, 0], fingers: [X, X, 3, 2, 1, 0] },
  '4:maj7': { frets: [0, 2, 1, 1, 0, 0], fingers: [0, 3, 1, 2, 0, 0] },
  '9:sus4': { frets: [X, 0, 2, 2, 3, 0], fingers: [X, 0, 1, 2, 3, 0] },
  '2:sus4': { frets: [X, X, 0, 2, 3, 3], fingers: [X, X, 0, 1, 2, 3] },
  '4:sus4': { frets: [0, 2, 2, 2, 0, 0], fingers: [0, 2, 3, 4, 0, 0] },
  '9:sus2': { frets: [X, 0, 2, 2, 0, 0], fingers: [X, 0, 1, 2, 0, 0] },
  '2:sus2': { frets: [X, X, 0, 2, 3, 0], fingers: [X, X, 0, 1, 3, 0] },
  '4:5': { frets: [0, 2, 2, X, X, X], fingers: [0, 1, 2, X, X, X] },
  '9:5': { frets: [X, 0, 2, 2, X, X], fingers: [X, 0, 1, 2, X, X] },
  '2:5': { frets: [X, X, 0, 2, 3, X], fingers: [X, X, 0, 1, 2, X] },
};

// movable forms: frets relative to the root's fret on the 6th (E-form) or 5th (A-form) string
const EFORM: Partial<Record<ChordQuality, Tpl>> = {
  maj: { frets: [0, 2, 2, 1, 0, 0], fingers: [1, 3, 4, 2, 1, 1] },
  min: { frets: [0, 2, 2, 0, 0, 0], fingers: [1, 3, 4, 1, 1, 1] },
  '7': { frets: [0, 2, 0, 1, 0, 0], fingers: [1, 3, 1, 2, 1, 1] },
  m7: { frets: [0, 2, 0, 0, 0, 0], fingers: [1, 3, 1, 1, 1, 1] },
  maj7: { frets: [0, X, 1, 1, 0, X], fingers: [1, X, 3, 4, 2, X] },
  sus4: { frets: [0, 2, 2, 2, 0, 0], fingers: [1, 2, 3, 4, 1, 1] },
  '5': { frets: [0, 2, 2, X, X, X], fingers: [1, 3, 4, X, X, X] },
};
const AFORM: Partial<Record<ChordQuality, Tpl>> = {
  maj: { frets: [X, 0, 2, 2, 2, 0], fingers: [X, 1, 3, 3, 3, 1] },
  min: { frets: [X, 0, 2, 2, 1, 0], fingers: [X, 1, 3, 4, 2, 1] },
  '7': { frets: [X, 0, 2, 0, 2, 0], fingers: [X, 1, 3, 1, 4, 1] },
  m7: { frets: [X, 0, 2, 0, 1, 0], fingers: [X, 1, 3, 1, 2, 1] },
  maj7: { frets: [X, 0, 2, 1, 2, 0], fingers: [X, 1, 3, 2, 4, 1] },
  sus4: { frets: [X, 0, 2, 2, 3, 0], fingers: [X, 1, 2, 3, 4, 1] },
  sus2: { frets: [X, 0, 2, 2, 0, 0], fingers: [X, 1, 3, 4, 1, 1] },
  '5': { frets: [X, 0, 2, 2, X, X], fingers: [X, 1, 3, 4, X, X] },
  dim: { frets: [X, 0, 1, 2, 1, X], fingers: [X, 1, 2, 4, 3, X] },
};

const STD_LOW = 40, STD_HIGH = 64;

/** How the player's tuning relates to standard: whole-neck shift, and extra frets on the low string (drop tunings). */
export function tuningOffset(t: Tuning): { shift: number; drop: number } {
  const s = t.strings;
  const shift = s[s.length - 1] - STD_HIGH;       // e.g. -1 for half-step down
  const drop = STD_LOW + shift - s[0];              // 2 for drop D / drop C
  return { shift, drop };
}

function withLowStringMuted(s: Shape): Shape {
  const barre = s.barre && { ...s.barre, from: s.barre.from + 1, to: s.barre.to + 1 };
  return { ...s, frets: [null, ...s.frets], fingers: [null, ...s.fingers], barre };
}

/**
 * The shape to finger for a sounding chord. Open shape when one exists (at the shifted name),
 * otherwise the lower of the E-form and A-form barres. Returns undefined for bass tunings or
 * chord types with no shape here.
 */
export function chordShape(root: number, q: ChordQuality, t: Tuning): Shape | undefined {
  if (t.strings.length === 7) {
    const shape = chordShape(root, q, { ...t, strings: t.strings.slice(1) });
    return shape && withLowStringMuted(shape);
  }
  if (q === 'N' || t.strings.length !== 6 || t.id.startsWith('bass')) return undefined;
  const { shift, drop } = tuningOffset(t);
  const r = (((root - shift) % 12) + 12) % 12; // shape name in standard tuning
  const adapt = (tpl: Tpl, base: number, form: string, barreFrom?: number): Shape => {
    const frets = tpl.frets.map(f => (f === null ? null : f + base));
    const fingers = tpl.fingers.slice();
    // A barre cannot stop the bass string two frets higher than the treble.
    if (drop) frets[0] = fingers[0] = null;
    const sh: Shape = { frets, fingers, form, shapeRoot: r };
    if (barreFrom !== undefined && base > 0) {
      const used = frets.map((f, i) => (f === base && fingers[i] === 1 ? i : -1)).filter(i => i >= 0);
      if (used.length >= 2) sh.barre = { fret: base, from: Math.min(...used), to: Math.max(...used) };
    }
    return sh;
  };
  // drop tunings: power chords on the low three strings are one finger across one fret
  if (q === '5' && drop === 2) {
    const f = (((root - t.strings[0]) % 12) + 12) % 12;
    const fr = f === 0 ? 0 : f;
    return { frets: [fr, fr, fr, null, null, null], fingers: fr ? [1, 1, 1, null, null, null] : [0, 0, 0, null, null, null], barre: fr ? { fret: fr, from: 0, to: 2 } : undefined, form: 'one-finger drop power chord', shapeRoot: r };
  }
  const open = OPEN[`${r}:${q}`];
  if (open && !(drop && open.frets[0] !== null && open.frets[0] !== 0 && q !== '5')) return adapt(open, 0, 'open');
  const fE = (((r - 4) % 12) + 12) % 12 || 12;   // root fret on the low E string (1..12)
  const fA = (((r - 9) % 12) + 12) % 12 || 12;   // root fret on the A string
  const e = EFORM[q], a = AFORM[q];
  if (e && (!a || fE <= fA) && !(drop && q === 'maj7')) return adapt(e, fE, q === '5' ? 'power chord, 6th-string root' : 'E-form barre', 0);
  if (a) return adapt(a, fA, q === '5' ? 'power chord, 5th-string root' : 'A-form barre', 1);
  if (e) return adapt(e, fE, 'E-form barre', 0);
  return undefined;
}

// smaller stand-ins for the barre chords learners meet first, keyed like OPEN (standard-tuning names);
// none of them uses the low string, so they work unchanged in drop tunings
const EASY: Record<string, { label: string; note: string; frets: (number | null)[]; fingers: (number | null)[] }[]> = {
  '5:maj': [
    { label: 'mini F', note: 'the top four strings only: a two-string barre instead of six', frets: [X, X, 3, 2, 1, 1], fingers: [X, X, 3, 2, 1, 1] },
    { label: 'Fmaj7', note: 'no barre at all; adds a soft major 7th (E) that suits most pop songs', frets: [X, X, 3, 2, 1, 0], fingers: [X, X, 3, 2, 1, 0] },
  ],
  '5:min': [{ label: 'mini Fm', note: 'the top four strings: a three-string barre at fret 1', frets: [X, X, 3, 1, 1, 1], fingers: [X, X, 3, 1, 1, 1] }],
  '11:min': [
    { label: 'mini Bm', note: 'the top four strings only, no barre', frets: [X, X, 4, 4, 3, 2], fingers: [X, X, 3, 4, 2, 1] },
    { label: 'Bm7', note: 'an open shape with a gentler colour (adds A)', frets: [X, 2, 0, 2, 0, 2], fingers: [X, 1, 0, 2, 0, 3] },
  ],
  '11:maj': [{ label: 'mini B', note: 'the top four strings, three fingers in a row', frets: [X, X, 4, 4, 4, 2], fingers: [X, X, 2, 3, 4, 1] }],
  '6:min': [{ label: 'mini F♯m', note: 'the top four strings: a three-string barre at fret 2', frets: [X, X, 4, 2, 2, 2], fingers: [X, X, 3, 1, 1, 1] }],
  '6:maj': [{ label: 'mini F♯', note: 'the mini F shape one fret higher', frets: [X, X, 4, 3, 2, 2], fingers: [X, X, 3, 2, 1, 1] }],
  '7:min': [{ label: 'Gm over D', note: 'the open D string carries the bass; one small barre at fret 3', frets: [X, X, 0, 3, 3, 3], fingers: [X, X, 0, 1, 1, 1] }],
  '10:maj': [{ label: 'mini B♭', note: 'the top four strings; the index takes the high E at fret 1', frets: [X, X, 3, 3, 3, 1], fingers: [X, X, 2, 3, 4, 1] }],
  '1:min': [{ label: 'C♯m over E', note: 'the open high E string rings along; no barre', frets: [X, X, 2, 1, 2, 0], fingers: [X, X, 2, 1, 3, 0] }],
  '3:maj': [{ label: 'mini E♭', note: 'the top four strings, no barre', frets: [X, X, 1, 3, 4, 3], fingers: [X, X, 1, 2, 4, 3] }],
  '8:maj': [{ label: 'mini A♭', note: 'the top four strings: a short barre at fret 1', frets: [X, X, 1, 1, 1, 4], fingers: [X, X, 1, 1, 1, 4] }],
};

/** Smaller stand-ins for a barre chord (none when the regular shape is already easy). */
export function easierShapes(root: number, q: ChordQuality, t: Tuning): { label: string; note: string; shape: Shape }[] {
  if (t.strings.length === 7) return easierShapes(root, q, { ...t, strings: t.strings.slice(1) })
    .map(e => ({ ...e, shape: withLowStringMuted(e.shape) }));
  if (t.strings.length !== 6) return [];
  const main = chordShape(root, q, t);
  if (!main || shapeDifficulty(main) < 3) return [];
  const { shift } = tuningOffset(t);
  const r = (((root - shift) % 12) + 12) % 12;
  return (EASY[`${r}:${q}`] ?? []).map(e => {
    const shape: Shape = { frets: e.frets.slice(), fingers: e.fingers.slice(), form: 'small shape', shapeRoot: r };
    const ones = e.frets.map((f, i) => (f !== null && f > 0 && e.fingers[i] === 1 ? i : -1)).filter(i => i >= 0);
    if (ones.length >= 2) shape.barre = { fret: e.frets[ones[0]]!, from: ones[0], to: ones[ones.length - 1] };
    return { label: e.label, note: e.note, shape };
  });
}

/** Sounding MIDI pitches of a shape in the given tuning (for playback). */
export function shapePitches(sh: Shape, t: Tuning): (number | null)[] {
  return sh.frets.map((f, i) => (f === null ? null : t.strings[i] + f));
}

/** How hard a shape is for a learner: 1 open chord .. 4 full barre with a stretch. */
export function shapeDifficulty(sh: Shape): number {
  if (sh.form === 'open') return sh.fingers.filter(f => f && f > 0).length >= 4 ? 2 : 1;
  if (sh.form === 'small shape') return sh.barre ? 2 : 1;
  if (sh.form.startsWith('power') || sh.form.startsWith('one-finger')) return 1;
  const span = Math.max(...sh.frets.filter((f): f is number => f !== null)) - Math.min(...sh.frets.filter((f): f is number => f !== null && f > 0));
  return sh.barre && sh.barre.to - sh.barre.from >= 4 ? (span >= 3 ? 4 : 3) : 2;
}

/** Fingers that move (or lift) when changing from one shape to the next: a change-drill cost. */
export function changeCost(a: Shape, b: Shape): number {
  let moves = 0;
  for (let i = 0; i < Math.max(a.frets.length, b.frets.length); i++) if (a.frets[i] !== b.frets[i] || a.fingers[i] !== b.fingers[i]) moves++;
  const jump = Math.abs(Math.min(...a.frets.map(f => f ?? 99)) - Math.min(...b.frets.map(f => f ?? 99)));
  return moves + (a.barre || b.barre ? 1 : 0) + Math.min(3, jump / 3);
}

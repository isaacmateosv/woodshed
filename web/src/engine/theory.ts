// Music theory: spelling, scale library, key finding, scale fitting, interval facts.

import type { KeyResult, Note, ScaleFit } from './types.ts';

export const LETTERS = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];
const NATURAL = [0, 2, 4, 5, 7, 9, 11];
const ACC: Record<number, string> = { [-2]: '𝄫', [-1]: '♭', 0: '', 1: '♯', 2: '𝄪' };

export const SHARP_NAMES = ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B'];
export const FLAT_NAMES = ['C', 'D♭', 'D', 'E♭', 'E', 'F', 'G♭', 'G', 'A♭', 'A', 'B♭', 'B'];
export const pc = (p: number) => ((Math.round(p) % 12) + 12) % 12;

/** Preferred tonic spelling (letter index + accidental) for a pitch class and quality. */
export function tonicSpelling(tonic: number, quality: 'major' | 'minor'): { letter: number; acc: number } {
  const major: Record<number, [number, number]> = {
    0: [0, 0], 1: [1, -1], 2: [1, 0], 3: [2, -1], 4: [2, 0], 5: [3, 0], 6: [3, 1], 7: [4, 0], 8: [5, -1], 9: [5, 0], 10: [6, -1], 11: [6, 0],
  };
  const minor: Record<number, [number, number]> = {
    0: [0, 0], 1: [0, 1], 2: [1, 0], 3: [2, -1], 4: [2, 0], 5: [3, 0], 6: [3, 1], 7: [4, 0], 8: [4, 1], 9: [5, 0], 10: [6, -1], 11: [6, 0],
  };
  const [letter, acc] = (quality === 'major' ? major : minor)[tonic];
  return { letter, acc };
}

/** Whether chromatic names in this key read better with flats (follows the tonic's own spelling). */
export function prefersFlats(tonic: number, quality: 'major' | 'minor'): boolean {
  const s = tonicSpelling(tonic, quality);
  return s.acc < 0 || (s.acc === 0 && (quality === 'minor' ? [0, 2, 5, 7].includes(tonic) : tonic === 5));
}

export function tonicName(tonic: number, quality: 'major' | 'minor'): string {
  const s = tonicSpelling(tonic, quality);
  return LETTERS[s.letter] + ACC[s.acc];
}

// degree names by semitone above the tonic, with the letter step they imply
const DEGREES_MINOR = ['1', '♭2', '2', '♭3', '3', '4', '♭5', '5', '♭6', '6', '♭7', '7'];
const DEGREES_MAJOR = ['1', '♭2', '2', '♭3', '3', '4', '♭5', '5', '♭6', '6', '♭7', '7'];
const DEGREE_STEP = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];

export function degreeName(semis: number, quality: 'major' | 'minor', lydian = false): string {
  const s = ((semis % 12) + 12) % 12;
  if (s === 6 && lydian) return '♯4';
  return (quality === 'major' ? DEGREES_MAJOR : DEGREES_MINOR)[s];
}

/** Spell a pitch relative to a key so letters follow the degree (E♭ minor -> G♭, not F♯). */
export function spell(p: number, tonic: number, quality: 'major' | 'minor', withOctave = false, lydian = false): string {
  const semis = (pc(p) - tonic + 12) % 12;
  const ts = tonicSpelling(tonic, quality);
  let step = DEGREE_STEP[semis];
  if (semis === 6 && lydian) step = 3;
  const letter = (ts.letter + step) % 7;
  let acc = pc(p) - NATURAL[letter];
  if (acc > 6) acc -= 12;
  if (acc < -6) acc += 12;
  if (Math.abs(acc) > 1) {
    // avoid double accidentals (the ♭5 of E♭ reads better as A than B𝄫)
    const flats = ts.acc < 0 || (quality === 'minor' && [0, 2, 5, 7].includes(tonic));
    const simple = flats ? FLAT_NAMES[pc(p)] : SHARP_NAMES[pc(p)];
    if (!withOctave) return simple;
    return simple + (Math.floor(Math.round(p) / 12) - 1);
  }
  const name = LETTERS[letter] + ACC[acc];
  if (!withOctave) return name;
  // octave follows the letter (B♯3 is the same key as C4)
  const octave = Math.floor((Math.round(p) - acc) / 12) - 1;
  return name + octave;
}

export interface ScaleDef {
  id: string;
  name: string;
  short: string;
  steps: number[];
  quality: 'major' | 'minor';
  mood: string;
}

export const SCALES: ScaleDef[] = [
  { id: 'minpent', name: 'minor pentatonic', short: 'minor pent.', steps: [0, 3, 5, 7, 10], quality: 'minor', mood: 'the rock and blues workhorse: no wrong notes, tough and vocal' },
  { id: 'blues', name: 'blues scale', short: 'blues', steps: [0, 3, 5, 6, 7, 10], quality: 'minor', mood: 'minor pentatonic plus the ♭5 "blue note", which adds a wink of tension' },
  { id: 'minhex', name: 'minor hexatonic', short: 'minor hexatonic', steps: [0, 2, 3, 5, 7, 10], quality: 'minor', mood: 'minor pentatonic plus the 2: smoother, more melodic, still ambiguous between Dorian and Aeolian' },
  { id: 'aeolian', name: 'natural minor (Aeolian)', short: 'natural minor', steps: [0, 2, 3, 5, 7, 8, 10], quality: 'minor', mood: 'dark and dramatic because of the ♭6' },
  { id: 'dorian', name: 'Dorian mode', short: 'Dorian', steps: [0, 2, 3, 5, 7, 9, 10], quality: 'minor', mood: 'minor with a hopeful glow, because of the natural 6' },
  { id: 'phrygian', name: 'Phrygian mode', short: 'Phrygian', steps: [0, 1, 3, 5, 7, 8, 10], quality: 'minor', mood: 'Spanish and metal menace, because of the ♭2' },
  { id: 'harmminor', name: 'harmonic minor', short: 'harmonic minor', steps: [0, 2, 3, 5, 7, 8, 11], quality: 'minor', mood: 'neo-classical drama: the ♭6 to 7 gap sounds exotic' },
  { id: 'majpent', name: 'major pentatonic', short: 'major pent.', steps: [0, 2, 4, 7, 9], quality: 'major', mood: 'sweet, open and country-ish' },
  { id: 'majblues', name: 'major blues scale', short: 'major blues', steps: [0, 2, 3, 4, 7, 9], quality: 'major', mood: 'major pentatonic with the ♭3 slipping into the 3: Southern rock in one move' },
  { id: 'ionian', name: 'major scale (Ionian)', short: 'major', steps: [0, 2, 4, 5, 7, 9, 11], quality: 'major', mood: 'bright and resolved' },
  { id: 'mixolydian', name: 'Mixolydian mode', short: 'Mixolydian', steps: [0, 2, 4, 5, 7, 9, 10], quality: 'major', mood: 'major with a bluesy ♭7: the classic rock sound' },
  { id: 'lydian', name: 'Lydian mode', short: 'Lydian', steps: [0, 2, 4, 6, 7, 9, 11], quality: 'major', mood: 'dreamy and floating, because of the ♯4' },
  { id: 'phrygdom', name: 'Phrygian dominant', short: 'Phrygian dominant', steps: [0, 1, 4, 5, 7, 8, 10], quality: 'major', mood: 'snake-charmer heat: major 3rd with a ♭2' },
];
export const scaleById = (id: string) => SCALES.find(s => s.id === id) ?? SCALES[0];

// Krumhansl–Kessler key profiles
const KK_MAJOR = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
const KK_MINOR = [6.33, 2.68, 3.52, 5.38, 2.6, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

function corr(a: number[], b: number[]): number {
  const n = a.length;
  const ma = a.reduce((x, y) => x + y, 0) / n, mb = b.reduce((x, y) => x + y, 0) / n;
  let num = 0, da = 0, db = 0;
  for (let i = 0; i < n; i++) { num += (a[i] - ma) * (b[i] - mb); da += (a[i] - ma) ** 2; db += (b[i] - mb) ** 2; }
  return da && db ? num / Math.sqrt(da * db) : 0;
}

/**
 * Duration-weighted pitch-class histogram. Notes that end phrases, ring long or carry vibrato
 * weigh more: they are where the ear decides where "home" is. Bent notes count at the pitch heard.
 */
export function pcHistogram(notes: Note[], phraseEnds: Set<number> = new Set()): number[] {
  const h = new Array(12).fill(0);
  notes.forEach((n, i) => {
    let w = Math.min(1.2, n.d) * (0.5 + n.conf * 0.5);
    if (phraseEnds.has(i)) w *= 1.6;
    if (n.vib) w *= 1.3;
    if (n.bend) {
      const held = n.release ? 0.5 : 0.75;
      h[pc(n.p + n.bend)] += w * held;
      h[pc(n.p)] += w * (1 - held);
    } else h[pc(n.p)] += w;
  });
  const s = h.reduce((x, y) => x + y, 0) || 1;
  return h.map(v => v / s);
}

export function fitScale(hist: number[], root: number, scale: ScaleDef): ScaleFit {
  const set = new Set(scale.steps.map(s => (root + s) % 12));
  let cov = 0;
  const outside: number[] = [];
  for (let i = 0; i < 12; i++) {
    if (set.has(i)) cov += hist[i];
    else if (hist[i] > 0.004) outside.push(i);
  }
  return { id: scale.id, name: scale.name, root, coverage: +cov.toFixed(3), outside };
}

/** Best scale on a given root: coverage first, then the simplest scale that explains the notes. */
export function bestScale(hist: number[], root: number, quality: 'major' | 'minor', prefer?: string): ScaleFit {
  let best: ScaleFit | null = null, bestScore = -Infinity;
  for (const sc of SCALES) {
    const f = fitScale(hist, root, sc);
    // unused scale tones make a scale a less specific explanation
    const used = sc.steps.filter(s => hist[(root + s) % 12] > 0.01).length;
    const unused = sc.steps.length - used;
    let score = f.coverage - 0.012 * sc.steps.length - 0.02 * unused;
    if (sc.quality !== quality) score -= 0.08;
    if (prefer && sc.id === prefer) score += 0.025;
    if (score > bestScore) { bestScore = score; best = f; }
  }
  return best!;
}

/** All 24 keys ranked by how well a pitch-class histogram fits their profile (Krumhansl–Kessler). */
export function keyScores(hist: number[]): { tonic: number; quality: 'major' | 'minor'; score: number }[] {
  const cands: { tonic: number; quality: 'major' | 'minor'; score: number }[] = [];
  for (let t = 0; t < 12; t++) {
    const rot = (prof: number[]) => prof.map((_, i) => prof[(i - t + 12) % 12]);
    cands.push({ tonic: t, quality: 'major', score: corr(hist, rot(KK_MAJOR)) });
    cands.push({ tonic: t, quality: 'minor', score: corr(hist, rot(KK_MINOR)) });
  }
  return cands.sort((a, b) => b.score - a.score);
}

export function findKey(notes: Note[], phraseEnds: Set<number>, override?: { tonic?: number; mode?: string; quality?: 'major' | 'minor' }): KeyResult {
  const hist = pcHistogram(notes, phraseEnds);
  const cands = keyScores(hist);
  let { tonic, quality } = cands[0];
  if (override?.tonic !== undefined) {
    tonic = override.tonic;
    const sc = override.mode ? scaleById(override.mode) : null;
    quality = sc ? sc.quality : override.quality ?? (cands.find(c => c.tonic === tonic)?.quality ?? quality);
  }
  const home = override?.mode ? fitScale(hist, tonic, scaleById(override.mode)) : bestScale(hist, tonic, quality);
  const top = cands[0].score, second = cands.find(c => !(c.tonic === cands[0].tonic && c.quality === cands[0].quality))!.score;
  const confidence = Math.max(0, Math.min(1, (top - second) * 4 + top * 0.5));
  return {
    tonic, quality,
    confidence: +confidence.toFixed(2),
    home,
    alternatives: cands.slice(1, 4).map(c => ({ ...c, score: +c.score.toFixed(3) })),
    pcWeights: hist.map(v => +v.toFixed(4)),
    flats: prefersFlats(tonic, quality),
  };
}

// ---- intervals: names, song cues, fretboard geometry ----

export const INTERVAL_NAMES = ['unison', 'minor 2nd', 'major 2nd', 'minor 3rd', 'major 3rd', 'perfect 4th', 'tritone', 'perfect 5th', 'minor 6th', 'major 6th', 'minor 7th', 'major 7th', 'octave'];

/** Widely used ear-training cues (opening intervals of well-known tunes). */
export const INTERVAL_SONGS: Record<number, { up?: string; down?: string }> = {
  1: { up: 'the "Jaws" theme', down: 'the start of "Für Elise"' },
  2: { up: '"Happy Birthday" (Hap-py BIRTH-)', down: '"Mary Had a Little Lamb"' },
  3: { up: '"Greensleeves" (A-LAS)', down: '"Hey Jude" (HEY-JUDE)' },
  4: { up: '"When the Saints Go Marching In" (Oh WHEN)', down: '"Swing Low, Sweet Chariot"' },
  5: { up: '"Here Comes the Bride" (HERE COMES)', down: '"Eine kleine Nachtmusik" (opening)' },
  6: { up: '"Maria" from West Side Story (Ma-RI-)', down: 'the riff of Black Sabbath\'s "Black Sabbath"' },
  7: { up: '"Twinkle Twinkle Little Star" (twin-kle LIT-)', down: '"The Flintstones" theme (FLINT-STONES)' },
  8: { up: 'the leap in Joplin\'s "The Entertainer" intro' },
  9: { up: '"My Bonnie Lies Over the Ocean" (MY BON-)', down: '"Nobody Knows the Trouble I\'ve Seen"' },
  10: { up: 'the original "Star Trek" theme' },
  11: {},
  12: { up: '"Somewhere Over the Rainbow" (SOME-WHERE)', down: '"Willow Weep for Me"' },
};

/**
 * How an interval looks on the neck, in the direction it moves (strings tuned in fourths). On a
 * guitar, a move that crosses the G and B strings needs one more fret, because B is a third above G.
 */
export function intervalShape(semis: number, guitar = true): string {
  const s = Math.abs(semis), down = semis < 0;
  if (s === 0) return 'the same note again';
  const frets = (n: number) => `${n} fret${n === 1 ? '' : 's'}`;
  const along = s <= 9 ? `${frets(s)} ${down ? 'down' : 'up'} the same string` : '';
  // [strings crossed, fret change] for a rising interval; a falling one mirrors both
  const ACROSS: Record<number, [number, number, string?]> = {
    1: [1, -4], 2: [1, -3], 3: [1, -2], 4: [1, -1], 5: [1, 0], 6: [1, 1], 7: [1, 2, 'the power-chord shape'],
    8: [2, -2], 9: [2, -1], 10: [2, 0], 11: [2, 1], 12: [2, 2, 'the octave shape'],
  };
  let across = '';
  const a = ACROSS[s];
  if (a) {
    const f = down ? -a[1] : a[1];
    const fret = f === 0 ? 'same fret' : `${frets(Math.abs(f))} ${f > 0 ? 'up' : 'down'}`;
    const str = a[0] === 1 ? `the next ${down ? 'thicker' : 'thinner'} string` : `skip a string toward the ${down ? 'thick' : 'thin'} side`;
    across = `${str}, ${fret}${a[2] ? ` (${a[2]})` : ''}`;
  }
  const gb = guitar && a ? `. Across the G and B strings, go one more fret ${down ? 'down' : 'up'}` : '';
  return [along, across].filter(Boolean).join(', or ') + gb;
}

export const withArticle = (w: string) => (/^[aeiou]/i.test(w) ? 'an ' : 'a ') + w;

export const DEGREE_CHARACTER: Record<string, { name: string; role: string }> = {
  '1': { name: 'Home', role: 'total rest, the end of the sentence' },
  '♭2': { name: 'Shadow', role: 'a dark half step that leans hard on home' },
  '2': { name: 'Stepping stone', role: 'a passing step, rarely a place to stop' },
  '♭3': { name: 'Blue sigh', role: 'the minor colour; sad, tough and vocal' },
  '3': { name: 'Sunshine', role: 'the major colour; bright and settled' },
  '4': { name: 'Lift', role: 'suspense that wants to fall to the 3 or rise to the 5' },
  '♯4': { name: 'Float', role: 'the Lydian sparkle' },
  '♭5': { name: 'Blue wink', role: 'the blue note; pass through it, do not park on it' },
  '5': { name: 'Pillar', role: 'strong and stable; a safe place to land' },
  '♭6': { name: 'Dark cloud', role: 'natural-minor drama, wants to fall to the 5' },
  '6': { name: 'Warm glow', role: 'the Dorian or major-6th brightness' },
  '♭7': { name: 'Bluesy pull', role: 'the rock-and-blues 7th, pulling up to home' },
  '7': { name: 'Itch', role: 'the leading tone, a half step below home' },
};

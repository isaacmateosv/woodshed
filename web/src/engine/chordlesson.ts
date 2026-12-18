// Chords -> a rhythm-guitar lesson. What a learner needs to play along: the chart bar by bar,
// the song's form, each chord as a shape on the neck (with smaller stand-ins and a capo that
// make them easier), the progression's story in Roman numerals, a strumming pattern to start
// from, and drills for the hardest chord changes. Pure and cheap: re-runs on every edit.

import type { BeatGrid, Chord, ChordQuality, Mnemonic, Note, Overrides, Transcription, Tuning } from './types.ts';
import { chordAtTime, chordTones, chordType } from './chords.ts';
import { changeCost, chordShape, easierShapes, shapeDifficulty, type Shape } from './chordshapes.ts';
import { tuningById } from './fretboard.ts';
import { beatPosition } from './rhythm.ts';
import { regrid } from './tempo.ts';
import { FLAT_NAMES, SHARP_NAMES, findKey, keyScores, prefersFlats, spell, tonicName } from './theory.ts';

export interface ChordUse {
  key: string;            // "9:min" (root:quality): stable id
  root: number;
  q: ChordQuality;
  name: string;           // "Am"
  numeral: string;        // "vi"
  role: string;           // story character: "Sad home"
  share: number;          // fraction of the playing time
  count: number;          // how many times it is played
  first: number;          // time it is first heard (s)
  shape?: Shape;
  easy?: { label: string; note: string; shape: Shape }[]; // smaller stand-ins for a barre chord
  difficulty: number;     // 1..4
}

export interface BarCell {
  index: number;          // bar number from 0
  t0: number;
  t1: number;
  slots: { beat: number; chord: string; numeral: string; key: string }[]; // chord changes inside the bar
}

export interface ChartLine { label: string; bars: number[]; repeatOf?: number }

export interface Loop {
  chords: string[];       // names, in the order the song plays them
  keys: string[];         // vocab keys
  numerals: string[];
  reps: number;
  nickname?: string;
  about?: string;
  relative?: string;      // the same loop read in the relative key
  story: string;          // "Home → Epic turn → Brighter side → Rock step"
}

export interface StrumPattern {
  slots: string[];        // per slot "D", "U" or "" (rest), one bar
  perBeat: number;        // 2, 3 or 4
  count: string[];        // counting syllables per slot: "1", "&", "e", "a", "trip", "let"
  bars: number;           // bars that play it (one stroke of difference allowed)
  share: number;          // of bars with strums
  accents: number[];      // strength per slot 0..1
  name?: string;          // a known pattern's nickname
  about?: string;
}

export interface ChangeDrill {
  from: string;
  to: string;
  times: number;
  cost: number;
  anchor?: string;        // a finger that stays put
  tip: string;
}

export interface ChordLesson {
  key: { tonic: number; quality: 'major' | 'minor'; name: string; confidence: number; flats: boolean };
  relative: { tonic: number; quality: 'major' | 'minor'; name: string };
  tuning: Tuning;
  grid: BeatGrid;
  vocab: ChordUse[];
  bars: BarCell[];
  lines: ChartLine[];
  form: string;           // "A A B A"
  loops: Loop[];
  strum: StrumPattern[];
  capo?: { fret: number; saving: number; shapes: { name: string; shape: string }[] };
  changes: ChangeDrill[];
  drills: string[];
  mnemonics: Mnemonic[];
  overview: string[];
  feel: 'straight' | 'swing';
  clarity: number;        // 0..1: how clearly the harmony came through (confidence, vocabulary size)
}

const RARE = new Set(['C♭', 'F♭', 'E♯', 'B♯']);
const NUMERALS = ['I', '♭II', 'II', '♭III', 'III', 'IV', '♯IV', 'V', '♭VI', 'VI', '♭VII', 'VII'];
const SUFFIX: Record<ChordQuality, string> = { dim: '°', '7': '7', m7: '7', maj7: 'maj7', sus4: 'sus4', sus2: 'sus2', '5': '5', maj: '', min: '', N: '' };

/** Story characters for chords by their degree, in a major or a minor key. */
function roleOf(semis: number, q: ChordQuality, quality: 'major' | 'minor'): string {
  const minorish = q === 'min' || q === 'm7';
  if (quality === 'major') {
    switch (semis) {
      case 0: return q === '7' ? 'Home with a push' : 'Home';
      case 2: return minorish ? 'Prep' : 'Bright push';
      case 4: return minorish ? 'Shadow' : 'Pull to the sad home';
      case 5: return minorish ? 'Bittersweet' : 'Lift';
      case 7: return 'Tension';
      case 9: return minorish ? 'Sad home' : 'Bright detour';
      case 10: return 'Rock swagger';
      case 8: return 'Epic turn';
      case 3: return 'Bold detour';
      case 11: return 'Edge';
      case 1: return 'Menace';
      default: return 'Colour';
    }
  }
  switch (semis) {
    case 0: return 'Home';
    case 3: return 'Brighter side';
    case 5: return minorish ? 'Lament' : 'Glow';
    case 7: return minorish ? 'Soft tension' : 'Strong pull home';
    case 8: return 'Epic turn';
    case 10: return 'Rock step';
    case 2: return 'Edge';
    case 1: return 'Menace';
    default: return 'Colour';
  }
}

const KNOWN: { seq: string[]; nickname: string; about: string }[] = [
  { seq: ['I', 'V', 'vi', 'IV'], nickname: 'The axis loop', about: 'the most-used loop in pop: home, tension, sad home, lift' },
  { seq: ['I', 'vi', 'IV', 'V'], nickname: 'The 50s loop', about: 'the doo-wop progression: home, sad home, lift, tension' },
  { seq: ['I', 'V', 'vi', 'iii', 'IV', 'I', 'IV', 'V'], nickname: 'The Canon loop', about: 'a bass line stepping down under eight chords, the template for countless ballads' },
  { seq: ['I', 'vi', 'ii', 'V'], nickname: 'The turnaround', about: 'the jazz and Motown circle back home: home, sad home, prep, tension' },
  { seq: ['ii', 'V', 'I'], nickname: 'The ii–V–I', about: 'the strongest cadence in jazz and soul: prep, tension, home' },
  { seq: ['I', 'IV', 'I', 'V', 'IV', 'I'], nickname: 'The 12-bar blues', about: 'home, lift, home, then tension, lift, home: the form behind blues and early rock' },
  { seq: ['I', 'IV', 'V'], nickname: 'Three-chord trick', about: 'the backbone of rock and roll, blues and folk' },
  { seq: ['I', '♭VII', 'IV'], nickname: 'Mixolydian rock', about: 'the ♭VII borrowed from Mixolydian gives classic-rock swagger' },
  { seq: ['i', '♭VII', '♭VI', 'V'], nickname: 'The Andalusian cadence', about: 'a stepwise fall to a dramatic major V' },
  { seq: ['i', '♭VI', '♭VII'], nickname: 'The minor march', about: 'the epic rock and film loop: home, epic turn, rock step' },
  { seq: ['i', '♭VII', '♭VI', '♭VII'], nickname: 'The minor march', about: 'stepping down and back up through the minor key' },
  { seq: ['i', 'iv', 'v'], nickname: 'Minor three-chord', about: 'the minor-key version of the three-chord trick' },
  { seq: ['i', 'iv'], nickname: 'Minor vamp', about: 'two chords, all mood' },
  { seq: ['I', 'IV'], nickname: 'Two-chord vamp', about: 'two chords swapping home and lift' },
];

// eighth-note bar patterns ("x" = stroke) players know by name
const STRUMS: Record<string, { name: string; about: string }> = {
  'x.xx.xxx': { name: 'The island strum', about: 'the campfire and pop staple. The missing stroke on beat 3 is what makes it bounce' },
  'x.xxx.xx': { name: 'The folk strum', about: 'one two-beat cell (down, down-up) played twice' },
  'x.x.x.x.': { name: 'Quarter-note downs', about: 'four even downstrokes: the punk and rock engine' },
  'xxxxxxxx': { name: 'Straight eighths', about: 'every down and every up: the pendulum fully on' },
  'x..x..x.': { name: 'The 3-3-2', about: 'three, three, two eighths (the tresillo). Pop, reggaeton and rock ballads all lean on it' },
  '.x.x.x.x': { name: 'The offbeat chop', about: 'only the "ands": reggae and ska. Keep it short and muted' },
  'x.x.xxxx': { name: 'The driving strum', about: 'two downs, then a burst of eighths into the next bar' },
};

const stripQ = (n: string) => n.replace(/(maj7|m7|7|5|sus4|sus2|dim|°)$/, '');
const plainNumeral = (n: string) => n.replace(/(maj7|7|5|sus4|sus2)$/, '');
const idOf = (c: { root: number; q: ChordQuality; bass?: number }) => (c.q === 'N' ? 'N' : `${c.root}:${c.q}${c.bass !== undefined ? '/' + c.bass : ''}`);

const relOf = (t: number, q: 'major' | 'minor') => (q === 'major' ? { tonic: (t + 9) % 12, quality: 'minor' as const } : { tonic: (t + 3) % 12, quality: 'major' as const });

/**
 * Notes alone confuse keys that share most of their notes: relative major and minor (C major and
 * A minor), and keys a fourth or fifth apart (E♭ Aeolian and B♭ Phrygian are the same seven notes).
 * The harmony decides where home is: the chord the music starts on, the one it ends on, the one at
 * the top of every four-bar line, and how long each candidate's home chord sounds. Every key the
 * notes allow (profile fit close to the best) is scored on that evidence, minus how much worse its
 * notes fit; the notes' own answer wins ties.
 */
export function resolveHome(chords: Chord[], grid: BeatGrid, hist: number[], tonic: number, quality: 'major' | 'minor'): { tonic: number; quality: 'major' | 'minor' } {
  const played = chords.filter(c => c.q !== 'N');
  if (!played.length) return { tonic, quality };
  const homeOf = (c: Chord, t: number, q: 'major' | 'minor') => c.root === t && (q === 'minor' ? ['min', 'm7', '5'] : ['maj', 'maj7', '7', '5', 'sus2', 'sus4']).includes(c.q);
  const cues: [Chord, number][] = [[played[0], 1.5], [played[played.length - 1], 1]];
  const bpb = grid.beatsPerBar || 4;
  let b0 = grid.downbeat;
  while (b0 < grid.beats.length && !chordAtTime(chords, grid.beats[b0] + 0.03)) b0 += bpb;
  for (let b = b0; b < grid.beats.length; b += 4 * bpb) { const c = chordAtTime(chords, grid.beats[b] + 0.03); if (c) cues.push([c, 1]); }
  const total = played.reduce((a, c) => a + c.d, 0) || 1;
  const evidence = (t: number, q: 'major' | 'minor') => {
    let s = 0;
    for (const [c, w] of cues) if (homeOf(c, t, q)) s += w;
    // time on the home chord: up to 3 points when it sounds the whole time
    return s + (3 * played.reduce((a, c) => a + (homeOf(c, t, q) ? c.d : 0), 0)) / total;
  };
  const ranked = keyScores(hist);
  const fit = (t: number, q: 'major' | 'minor') => ranked.find(c => c.tonic === t && c.quality === q)!.score;
  const top = fit(tonic, quality);
  let best = { tonic, quality }, bestS = evidence(tonic, quality);
  for (const c of ranked) {
    if (c.score < top - 0.15) break;
    if (c.tonic === tonic && c.quality === quality) continue;
    const s = evidence(c.tonic, c.quality) - 10 * (top - c.score);
    if (s > bestS + 0.25) { best = { tonic: c.tonic, quality: c.quality }; bestS = s; }
  }
  return best;
}

/** A chord's name spelled for a key (A♭ in E♭ major, G♯ in E major). */
export function chordLabel(c: { root: number; q: ChordQuality; bass?: number }, tonic: number, quality: 'major' | 'minor'): string {
  if (c.q === 'N') return '—';
  const flats = prefersFlats(tonic, quality);
  const rn = (r: number) => {
    const s = spell(60 + r, tonic, quality);
    return RARE.has(s) || /[𝄫𝄪]/.test(s) ? (flats ? FLAT_NAMES[r] : SHARP_NAMES[r]) : s;
  };
  return rn(c.root) + (chordType(c.q)?.suffix ?? '') + (c.bass !== undefined ? '/' + rn(c.bass) : '');
}

export function buildChordLesson(tr: Transcription, ov: Overrides = {}): ChordLesson {
  const tuning = tuningById(tr.settings.tuning);
  let grid = tr.grid;
  if (ov.bpm && Math.abs(ov.bpm - grid.bpm) > 0.05) grid = regrid(grid, ov.bpm, tr.duration);
  if (ov.downbeatShift) grid = { ...grid, downbeat: (((grid.downbeat + ov.downbeatShift) % 4) + 4) % 4 };
  const chords = (tr.chords ?? []).filter(c => c.d > 0);
  const played = chords.filter(c => c.q !== 'N');
  const total = played.reduce((s, c) => s + c.d, 0) || 1;
  const beats = grid.beats;
  const bpb = grid.beatsPerBar || 4;

  // ---- bars from the grid (chord ids now, names once the key is known)
  const chordAt = (t: number) => chords.find(c => t >= c.t - 0.02 && t < c.t + c.d - 0.02);
  type RawBar = { t0: number; t1: number; slots: { beat: number; c?: Chord }[] };
  let raw: RawBar[] = [];
  for (let b = grid.downbeat; b + 1 < beats.length; b += bpb) {
    const t0 = beats[b], t1 = beats[Math.min(beats.length - 1, b + bpb)] ?? t0 + bpb * 60 / grid.bpm;
    const slots: RawBar['slots'] = [];
    for (let j = 0; j < bpb && b + j < beats.length; j++) {
      const found = chordAt(beats[b + j] + 0.03);
      const c = found && found.q !== 'N' ? found : undefined;
      const last = slots[slots.length - 1];
      if (!last || (last.c ? idOf(last.c) : 'N') !== (c ? idOf(c) : 'N')) slots.push({ beat: j, c });
    }
    raw.push({ t0, t1, slots });
  }
  // a short pickup before the first full bar: keep it only if it holds a chord
  if (grid.downbeat > 0 && beats.length) {
    const c = chordAt(beats[0] + 0.03);
    if (c && c.q !== 'N' && raw[0] && raw[0].slots[0].c && idOf(raw[0].slots[0].c) !== idOf(c)) raw.unshift({ t0: beats[0], t1: beats[grid.downbeat], slots: [{ beat: bpb - grid.downbeat, c }] });
  }
  const silent = (bc: RawBar) => bc.slots.every(s => !s.c);
  while (raw.length && silent(raw[0])) raw.shift();
  while (raw.length && silent(raw[raw.length - 1])) raw.pop();
  raw = raw.slice();

  // ---- key: chord tones as weighted pseudo-notes (roots count most), through the same key finder
  const pseudo: Note[] = [];
  for (const c of played) chordTones(c.root, c.q).forEach((p, i) => pseudo.push({ id: 'k', t: c.t, d: c.d * (i === 0 ? 1.6 : 1), p: 60 + p, vel: 1, conf: 1, art: 'pick' }));
  const k = findKey(pseudo, new Set(), { tonic: ov.tonic, mode: ov.mode });
  let tonic = k.tonic, quality = k.quality;
  if (ov.tonic === undefined) ({ tonic, quality } = resolveHome(chords, grid, k.pcWeights, tonic, quality));
  const flats = prefersFlats(tonic, quality);
  const relative = relOf(tonic, quality);
  const keyName = `${tonicName(tonic, quality)} ${quality}`;
  const relName = `${tonicName(relative.tonic, relative.quality)} ${relative.quality}`;
  const rootName = (r: number) => {
    const s = spell(60 + r, tonic, quality);
    return RARE.has(s) || /[𝄫𝄪]/.test(s) ? (flats ? FLAT_NAMES[r] : SHARP_NAMES[r]) : s;
  };
  const nameOf = (c: { root: number; q: ChordQuality; bass?: number }) =>
    c.q === 'N' ? '—' : rootName(c.root) + (chordType(c.q)?.suffix ?? '') + (c.bass !== undefined ? '/' + rootName(c.bass) : '');
  const numeralIn = (c: { root: number; q: ChordQuality }, t: number) => {
    if (c.q === 'N') return '—';
    let n = NUMERALS[(c.root - t + 12) % 12];
    if (c.q === 'min' || c.q === 'm7' || c.q === 'dim') n = n.toLowerCase();
    return n + SUFFIX[c.q];
  };
  const numeralOf = (c: { root: number; q: ChordQuality }) => numeralIn(c, tonic);

  // ---- vocabulary, in the order the song introduces it
  const vmap = new Map<string, ChordUse>();
  for (const c of played) {
    const key = `${c.root}:${c.q}`;
    let u = vmap.get(key);
    if (!u) {
      const shape = chordShape(c.root, c.q, tuning);
      const easy = easierShapes(c.root, c.q, tuning);
      u = {
        key, root: c.root, q: c.q, name: nameOf({ root: c.root, q: c.q }), numeral: numeralOf(c),
        role: roleOf((c.root - tonic + 12) % 12, c.q, quality), share: 0, count: 0, first: +c.t.toFixed(2),
        shape, easy: easy.length ? easy : undefined, difficulty: shape ? shapeDifficulty(shape) : 3,
      };
      vmap.set(key, u);
    }
    u.share += c.d / total;
    u.count++;
  }
  const vocab = [...vmap.values()];
  vocab.forEach(u => (u.share = +u.share.toFixed(3)));
  const useOf = (c: Chord) => vmap.get(`${c.root}:${c.q}`)!;

  const bars: BarCell[] = raw.map((bc, i) => ({
    index: i, t0: +bc.t0.toFixed(3), t1: +bc.t1.toFixed(3),
    slots: bc.slots.map(s => ({ beat: s.beat, chord: s.c ? nameOf(s.c) : '—', numeral: s.c ? numeralOf(s.c) : '—', key: s.c ? `${s.c.root}:${s.c.q}` : 'N' })),
  }));

  // ---- chart lines of four bars; identical lines share a letter: the song's form at a glance
  const lines: ChartLine[] = [];
  const sig = (bs: BarCell[]) => bs.map(bc => bc.slots.map(s => s.beat + s.chord).join(',')).join('|');
  const seen = new Map<string, number>();
  let letter = 0;
  for (let i = 0; i < bars.length; i += 4) {
    const bs = bars.slice(i, i + 4);
    const key = sig(bs);
    const prev = seen.get(key);
    if (prev !== undefined) lines.push({ label: lines[prev].label, bars: bs.map(b => b.index), repeatOf: prev });
    else { seen.set(key, lines.length); lines.push({ label: String.fromCharCode(65 + (letter++ % 26)), bars: bs.map(b => b.index) }); }
  }
  const form = lines.map(l => l.label).join(' ');

  // ---- loops: the repeating chord cycle, in the phase the song first plays it
  const seq = played.reduce<Chord[]>((a, c) => {
    const last = a[a.length - 1];
    if (last && last.root === c.root && last.q === c.q) return a;
    a.push(c);
    return a;
  }, []);
  const ids = seq.map(c => `${c.root}:${c.q}`);
  const loops: Loop[] = [];
  let bestL = 0, bestCov = 0;
  for (let L = 2; L <= 8 && L * 2 <= ids.length; L++) {
    let same = 0;
    for (let i = 0; i + L < ids.length; i++) if (ids[i] === ids[i + L]) same++;
    const cov = same / (ids.length - L);
    if (cov > bestCov + 0.05) { bestCov = cov; bestL = L; }
  }
  if (bestL && bestCov >= 0.6) {
    const counts = new Map<string, { n: number; first: number }>();
    for (let i = 0; i + bestL <= ids.length; i++) {
      const w = ids.slice(i, i + bestL).join(' ');
      const e = counts.get(w);
      if (e) e.n++; else counts.set(w, { n: 1, first: i });
    }
    const topKeys = [...counts.entries()].sort((a, b) => b[1].n - a[1].n || a[1].first - b[1].first)[0][0].split(' ');
    const us = topKeys.map(x => vmap.get(x)!);
    const nums = us.map(u => u.numeral);
    const relNums = us.map(u => numeralIn(u, relative.tonic));
    const reps = Math.max(1, Math.round(ids.length / bestL));
    const loop: Loop = { chords: us.map(u => u.name), keys: topKeys, numerals: nums, reps, story: us.map(u => u.role).join(' → ') };
    const matchIn = (plain: string[]) => {
      for (const kn of KNOWN) {
        const L = kn.seq.length;
        if (plain.length !== L) continue;
        for (let r = 0; r < L; r++) if (kn.seq.every((x, i) => x === plain[(i + r) % L])) return { kn, r };
      }
      return undefined;
    };
    const direct = matchIn(nums.map(plainNumeral));
    const viaRel = direct ? undefined : matchIn(relNums.map(plainNumeral));
    const m = direct ?? viaRel;
    if (m) {
      loop.nickname = m.kn.nickname;
      loop.about = m.kn.about + (m.r ? `; here it starts from ${(viaRel ? relNums : nums)[0]}` : '');
    }
    loop.relative = `${nums.join('–')} in ${keyName} is ${relNums.join('–')} in ${relName}${viaRel ? `, where it is ${m!.kn.nickname.replace(/^The /, 'the ')}` : ''}.`;
    loops.push(loop);
  }

  // ---- strumming: attacks on the beat grid -> the consensus bar pattern, pendulum strokes
  const hits = (tr.strums ?? []).filter(s => s.a >= 0.05);
  const pos = hits.map(s => beatPosition(s.t, beats));
  const err = (sub: number) => pos.reduce((e, p) => e + Math.abs(p * sub - Math.round(p * sub)) / sub, 0) / Math.max(1, pos.length);
  const swing = pos.length >= 8 && err(3) < err(4) * 0.7;
  const perBeat = swing ? 3 : 4;
  const barSlots = new Map<number, number[]>();
  hits.forEach((s, i) => {
    const q = Math.round(pos[i] * perBeat) / perBeat;
    if (Math.abs(q - pos[i]) > 0.3 / perBeat) return;
    const rel = q - grid.downbeat;
    const bar = Math.floor(rel / bpb + 1e-6), slot = Math.round((rel - bar * bpb) * perBeat);
    if (bar < 0) return;
    if (!barSlots.has(bar)) barSlots.set(bar, new Array(bpb * perBeat).fill(0));
    const arr = barSlots.get(bar)!;
    arr[slot % arr.length] = Math.max(arr[slot % arr.length], s.a);
  });
  const full = [...barSlots.values()].filter(arr => arr.filter(v => v > 0).length >= 2);
  const allHits = full.flatMap(a => a.map((v, i) => (v > 0 ? i : -1)).filter(i => i >= 0));
  const eighths = !swing && allHits.length > 0 && allHits.filter(i => i % 2 === 0).length / allHits.length >= 0.85;
  const step = eighths ? 2 : 1;
  const slotsPerBeat = perBeat / step;
  const reducedBars = full.map(arr => arr.filter((_, i) => i % step === 0));
  const COUNT: Record<number, string[]> = { 2: ['', '&'], 3: ['', 'trip', 'let'], 4: ['', 'e', '&', 'a'] };
  const toPattern = (keyStr: string, bars: number[][]): StrumPattern => {
    const n = keyStr.length;
    const close = bars.filter(r => r.reduce((d, v, i) => d + ((v > 0) !== (keyStr[i] === 'x') ? 1 : 0), 0) <= 1);
    const acc = new Array(n).fill(0).map((_, i) => {
      const vs = close.map(r => r[i]).filter(v => v > 0);
      return vs.length ? +(vs.reduce((x, y) => x + y, 0) / vs.length).toFixed(2) : 0;
    });
    const top = Math.max(...acc, 1e-9);
    return {
      slots: keyStr.split('').map((ch, i) => (ch === 'x' ? (slotsPerBeat === 3 ? (i % 3 === 0 ? 'D' : 'U') : i % 2 === 0 ? 'D' : 'U') : '')),
      perBeat: slotsPerBeat,
      count: keyStr.split('').map((_, i) => (i % slotsPerBeat === 0 ? String(i / slotsPerBeat + 1) : COUNT[slotsPerBeat][i % slotsPerBeat])),
      bars: close.length,
      share: +(close.length / Math.max(1, bars.length)).toFixed(2),
      accents: acc.map(v => +(v / top).toFixed(2)),
      ...(slotsPerBeat === 2 && bpb === 4 ? STRUMS[keyStr] ?? {} : {}),
    };
  };
  const strum: StrumPattern[] = [];
  if (reducedBars.length >= 2) {
    // consensus: a slot belongs to the pattern when at least half the bars strike it
    const n = reducedBars[0].length;
    const cons = new Array(n).fill(0).map((_, i) => (reducedBars.filter(r => r[i] > 0).length / reducedBars.length >= 0.5 ? 'x' : '.')).join('');
    if (cons.includes('x')) strum.push(toPattern(cons, reducedBars));
    // a second, exact pattern that several bars share (a variation, e.g. the bar before a change)
    const exact = new Map<string, number>();
    for (const r of reducedBars) { const k2 = r.map(v => (v > 0 ? 'x' : '.')).join(''); exact.set(k2, (exact.get(k2) ?? 0) + 1); }
    const alt = [...exact.entries()].filter(([k2, c]) => c >= 2 && k2 !== cons && [...k2].filter((ch, i) => ch !== cons[i]).length >= 2).sort((x, y) => y[1] - x[1])[0];
    if (alt) strum.push(toPattern(alt[0], reducedBars));
  } else if (reducedBars.length === 1) {
    strum.push(toPattern(reducedBars[0].map(v => (v > 0 ? 'x' : '.')).join(''), reducedBars));
  }

  // ---- capo: the fret that turns the most barre chords into open shapes
  let capo: ChordLesson['capo'];
  const cost = (c: number) => vocab.reduce((s, u) => { const sh = chordShape(u.root - c, u.q, tuning); return s + u.share * (sh ? shapeDifficulty(sh) : 4); }, 0);
  if (tuning.strings.length === 6 && vocab.length) {
    const base = cost(0);
    let best = 0, bestCost = base;
    for (let c = 1; c <= 7; c++) { const v = cost(c); if (v < bestCost - 1e-9) { bestCost = v; best = c; } }
    if (best && (base - bestCost) / base >= 0.25) {
      const order = loops[0] ? loops[0].keys.map(x => vmap.get(x)!).concat(vocab.filter(u => !loops[0].keys.includes(u.key))) : vocab;
      capo = {
        fret: best, saving: +((base - bestCost) / base).toFixed(2),
        shapes: order.map(u => ({ name: u.name, shape: (flats ? FLAT_NAMES : SHARP_NAMES)[(u.root - best + 12) % 12] + (chordType(u.q)?.suffix ?? '') })),
      };
    }
  }

  // ---- chord changes worth drilling
  const pairCount = new Map<string, number>();
  for (let i = 1; i < seq.length; i++) {
    const a = `${seq[i - 1].root}:${seq[i - 1].q}`, b = `${seq[i].root}:${seq[i].q}`;
    if (a !== b) pairCount.set(a + '>' + b, (pairCount.get(a + '>' + b) ?? 0) + 1);
  }
  const labels = ['6th', '5th', '4th', '3rd', '2nd', '1st'];
  const changes: ChangeDrill[] = [...pairCount.entries()].map(([pk, times]) => {
    const [a, b] = pk.split('>').map(x => vmap.get(x)!);
    const c = a.shape && b.shape ? changeCost(a.shape, b.shape) : 6;
    let anchor: string | undefined;
    if (a.shape && b.shape) {
      for (let s = 0; s < 6; s++) {
        const fa = a.shape.frets[s], fb = b.shape.frets[s];
        if (fa && fa === fb && a.shape.fingers[s] && a.shape.fingers[s] === b.shape.fingers[s]) {
          anchor = `finger ${a.shape.fingers[s]} stays on the ${labels[s]} string, fret ${fa}`;
          break;
        }
      }
    }
    const same = a.shape && b.shape && a.shape.form === b.shape.form && a.shape.form !== 'open';
    const shift = same ? Math.min(...b.shape!.frets.filter((f): f is number => f !== null)) - Math.min(...a.shape!.frets.filter((f): f is number => f !== null)) : 0;
    const tip = same && shift
      ? `Same shape, moved ${Math.abs(shift)} fret${Math.abs(shift) === 1 ? '' : 's'} ${shift > 0 ? 'up' : 'down'} the neck: keep the hand's shape and slide it.`
      : anchor ? `Pivot on the anchor: ${anchor}; move the other fingers together as one shape.`
        : 'Lift all fingers together, picture the target shape, and land them at the same time, bass string first.';
    return { from: a.name, to: b.name, times, cost: +c.toFixed(1), anchor, tip };
  }).sort((x, y) => y.cost * Math.sqrt(y.times) - x.cost * Math.sqrt(x.times));

  const bpm = Math.round(grid.bpm);
  const drills: string[] = [];
  changes.slice(0, 3).forEach(ch => drills.push(`One-minute changes, ${ch.from} ⇄ ${ch.to}: strum each chord once and switch, for 60 seconds. Count the clean changes and try to beat yesterday's number. ${ch.tip}`));
  if (strum[0]) drills.push(`Strum the pattern on muted strings (fretting hand resting on them) at ${Math.max(50, Math.round(bpm * 0.6))} BPM, saying it out loud. The hand swings down and up on every ${slotsPerBeat === 2 ? 'eighth' : slotsPerBeat === 3 ? 'triplet' : 'sixteenth'} and only touches the strings on the marked strokes.`);
  const hardest = vocab.filter(u => u.difficulty >= 3).slice(0, 2);
  hardest.forEach(u => drills.push(`Barre check for ${u.name}: fret it, then pick each string slowly. For any dead string, roll the index finger slightly onto its bony edge and bring the thumb lower behind the neck.${u.easy ? ` Until it rings, play ${u.easy[0].label} instead.` : ''}`));
  drills.push(`Play along with the chord synth at ${Math.round(bpm * 0.7)} → ${Math.round(bpm * 0.85)} → ${bpm} BPM. Move up only after two clean passes.`);

  // ---- mnemonics
  const mnemonics: Mnemonic[] = [];
  if (loops[0]) {
    mnemonics.push({ kind: 'story', label: 'Story of the loop', text: loops[0].story });
    mnemonics.push({ kind: 'chant', label: 'Say the numbers', text: loops[0].numerals.join(' – ') });
  }
  if (strum[0]) {
    const s = strum[0];
    const words = s.slots.map(x => (x === 'D' ? 'Down' : x === 'U' ? 'up' : '·'));
    mnemonics.push({ kind: 'rhythm', label: s.name ? `Say the strum (${s.name.replace(/^The /, 'the ')})` : 'Say the strum', text: words.join(' ').replace(/(· )+/g, '(miss) ').replace(/ ·$/, ' (miss)').trim() });
    mnemonics.push({ kind: 'rhythm', label: 'Count it', text: s.count.map((c, i) => (s.slots[i] ? c : `(${c})`)).join(' ') });
  }
  for (const u of vocab) {
    const sh = u.shape;
    if (!sh || sh.form === 'open') continue;
    const fret = Math.min(...sh.frets.filter((f): f is number => f !== null && f > 0));
    const open = sh.form.startsWith('E-form') ? 'E' : sh.form.startsWith('A-form') ? 'A' : '';
    const qs = chordType(u.q)?.suffix ?? '';
    if (open) mnemonics.push({ kind: 'shape', label: `${u.name} shape`, text: `${u.name} is the open ${open}${qs} shape slid up to fret ${fret}, with the index finger as the nut.` });
    else if (sh.form.startsWith('power')) mnemonics.push({ kind: 'shape', label: `${u.name} shape`, text: `${u.name}: root on the ${sh.form.includes('6th') ? '6th' : '5th'} string at fret ${fret}, then two frets up on the next two strings. Every power chord is this same three-finger box.` });
    if (mnemonics.length >= 8) break;
  }
  if (tuning.id === 'eb') mnemonics.push({ kind: 'shape', label: 'Half-step-down tuning', text: 'Shapes are named for standard tuning: tune down a half step and play them as written to sound like the record.' });

  // ---- how much to trust the chart: confidence, and whether the vocabulary is song-sized
  const confW = played.reduce((a, c) => a + c.conf * c.d, 0) / total;
  const perMin = vocab.length / Math.max(0.5, total / 60);
  const clarity = +Math.max(0, Math.min(1, confW - Math.max(0, vocab.length - 8) * 0.04 - Math.max(0, perMin - 16) * 0.01)).toFixed(2);

  // ---- overview
  const overview: string[] = [];
  if (clarity < 0.5 || vocab.length > 12) overview.push(`The harmony is hard to hear in this stretch (${vocab.length} different chords found; a lead part or busy mix may be covering the rhythm guitar). Treat the chart as a rough guide and try trimming to a verse, chorus or riff where the chords are clear.`);
  overview.push(`Key: ${keyName}. ${vocab.length} chord${vocab.length === 1 ? '' : 's'}: ${vocab.map(u => `${u.name} (${u.numeral})`).join(', ')}.`);
  if (loops[0]) {
    const l = loops[0];
    overview.push(`Main loop: ${l.chords.join(' – ')} (${l.numerals.join(' – ')}), about ${l.reps} times${l.nickname ? `. ${l.nickname}: ${l.about}` : ''}.`);
    if (l.relative) overview.push(`Same chords, other view: ${l.relative} Relative keys share every chord; the one the song keeps landing on is home.`);
  }
  if (lines.length > 1) overview.push(`Form in four-bar lines: ${form}. Lines with the same letter are the same chords.`);
  const barres = vocab.filter(u => u.difficulty >= 3);
  if (barres.length) {
    const subs = barres.filter(u => u.easy).map(u => `${u.name} → ${u.easy!.map(e => e.label).join(' or ')}`);
    overview.push(`Barre chords: ${barres.map(u => u.name).join(', ')}.${subs.length ? ` Smaller stand-ins: ${subs.join('; ')}.` : ''}${capo ? ` Or put a capo on fret ${capo.fret} and play ${capo.shapes.map(s => s.shape).join(' – ')} shapes.` : ''}`);
  } else overview.push('Every chord here has an open or power-chord shape.');
  if (strum[0]) overview.push(`Strumming: ${swing ? 'a swung (shuffle) feel' : eighths ? 'an eighth-note feel' : 'a sixteenth-note feel'} at about ${bpm} BPM${strum[0].name ? `, close to ${strum[0].name.replace(/^The /, 'the ')}: ${strum[0].about}` : ''}. The pattern is a starting point taken from the track's attacks: trust your ear over it.`);
  if (tuning.id === 'eb') overview.push('The record is tuned a half step down: shapes are named as you finger them in that tuning.');
  if (k.confidence < 0.35) overview.push('The key is ambiguous here: the numerals are a best guess.');

  return {
    key: { tonic, quality, name: keyName, confidence: k.confidence, flats },
    relative: { ...relative, name: relName },
    tuning, grid, vocab, bars, lines, form, loops, strum, capo, changes: changes.slice(0, 6), drills, mnemonics, overview,
    feel: swing ? 'swing' : 'straight',
    clarity,
  };
}

export { stripQ, roleOf, idOf };

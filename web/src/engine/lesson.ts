// Transcription -> Lesson. Pure and fast: re-runs on every edit.
// Turns notes into phrases a player can learn: what scale and shape they live in, why the notes
// work, what to call them so they stick (mnemonics), and how to practise them.

import { partOf, type Chunk, type Lesson, type Mnemonic, type Note, type Overrides, type Phrase, type ScaleFit, type TechniqueTag, type Transcription } from './types.ts';
import { analyseGroove, noteRoles, type NoteRole } from './bassline.ts';
import { chordLabel, resolveHome } from './chordlesson.ts';
import { assignFingering, pentatonicBox, stringLabels, tuningById } from './fretboard.ts';
import { quantize, rhythmCells, SUB_NAMES, tripletShare, type Placed } from './rhythm.ts';
import { regrid } from './tempo.ts';
import {
  bestScale, DEGREE_CHARACTER, degreeName, findKey, fitScale, INTERVAL_NAMES, INTERVAL_SONGS, intervalShape, pc,
  pcHistogram, scaleById, spell, tonicName, withArticle,
} from './theory.ts';

export const TECHNIQUES: Record<string, { label: string; plural: string; how: string }> = {
  pick: { label: 'picked note', plural: 'picked notes', how: 'Pick it.' },
  hammer: { label: 'hammer-on', plural: 'hammer-ons', how: 'Fret a higher note on the same string without picking: snap the finger down just behind the fret.' },
  pull: { label: 'pull-off', plural: 'pull-offs', how: 'Flick the fretting finger off sideways (slightly downward) so it plucks the string, sounding the lower fretted note.' },
  tap: { label: 'tap', plural: 'taps', how: 'Hammer the note with a picking-hand finger (middle finger keeps the pick ready), then pull off sideways to the fretted note.' },
  slide: { label: 'slide', plural: 'slides', how: 'Keep pressure on and glide to the target fret without lifting; only the first note is picked.' },
  bend: { label: 'bend', plural: 'bends', how: 'Push (or pull) the string across the fret with 2–3 fingers stacked behind each other; turn the wrist like a door knob rather than pushing with the finger alone.' },
  release: { label: 'release', plural: 'releases', how: 'Let a held bend come back down to the fretted pitch smoothly, keeping the string ringing.' },
  prebend: { label: 'pre-bend', plural: 'pre-bends', how: 'Bend silently first, pick, then release: the note "falls" into place.' },
  vibrato: { label: 'vibrato', plural: 'vibrato', how: 'Rock the wrist so the string bends up and back in an even pulse; the pitch only goes up from the fretted note.' },
  barvib: { label: 'whammy vibrato', plural: 'whammy vibrato', how: 'Flutter the bar with the picking hand; the pitch wobbles above and below the note.' },
  tremolo: { label: 'tremolo picking', plural: 'tremolo picking', how: 'Very fast alternate picking from a loose wrist, as small a motion as possible, keeping the rate even.' },
  dive: { label: 'whammy dive', plural: 'whammy dives', how: 'Push the bar down while the note sustains; control the speed, then let it come back.' },
  harmonic: { label: 'harmonic', plural: 'harmonics', how: 'Pinch or tap harmonic: the note squeals an octave or more above the fretted pitch. For a pinch harmonic, let the thumb graze the string right after the pick.' },
  trill: { label: 'trill', plural: 'trills', how: 'Rapid hammer-on/pull-off alternation between two notes; keep it even and relaxed.' },
  slidein: { label: 'slide in', plural: 'slide-ins', how: 'Start a couple of frets away and glide into the note as you pick.' },
  slideout: { label: 'slide out', plural: 'slide-outs', how: 'Let the note fall away down the neck while easing pressure.' },
};

const fmtList = (a: string[]) => (a.length <= 1 ? a.join('') : a.slice(0, -1).join(', ') + ' and ' + a[a.length - 1]);
const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? '' : 's'}`;

export function techniqueCounts(notes: Note[]): TechniqueTag[] {
  const c: Record<string, number> = {};
  const inc = (k: string) => (c[k] = (c[k] ?? 0) + 1);
  notes.forEach((n, i) => {
    if (n.art === 'hammer') inc('hammer');
    if (n.art === 'pull') inc('pull');
    if (n.art === 'tap') inc('tap');
    if (n.art === 'slide') inc('slide');
    if (n.bend) { inc(n.prebend ? 'prebend' : 'bend'); if (n.release && !n.prebend) inc('release'); }
    if (n.vib) inc(n.vib.kind === 'bar' ? 'barvib' : 'vibrato');
    if (n.trem) inc('tremolo');
    if (n.dive) inc('dive');
    if (n.harm) inc('harmonic');
    if (n.slideIn) inc('slidein');
    if (n.slideOut) inc('slideout');
    void i;
  });
  return Object.entries(c).map(([id, count]) => ({ id, count })).sort((a, b) => b.count - a.count);
}

// ---------------- phrase segmentation ----------------

function splitPhrases(notes: Note[], placed: Placed[], beatDur: number): number[][] {
  const out: number[][] = [];
  let cur: number[] = [];
  notes.forEach((n, i) => {
    if (cur.length) {
      const prev = notes[cur[cur.length - 1]];
      const gap = n.t - (prev.t + prev.d);
      const ringing = prev.d >= Math.max(0.45, 0.9 * beatDur) && !!(prev.vib || prev.bend || prev.dive || prev.trem) && cur.length >= 3;
      if (gap >= Math.max(0.2, 0.45 * beatDur) || (ringing && gap > 0.015)) { out.push(cur); cur = []; }
    }
    cur.push(i);
  });
  if (cur.length) out.push(cur);

  // split long phrases at the most natural internal break
  const split = (ph: number[]): number[][] => {
    const m = motifOf(ph.map(i => notes[i].p));
    const max = m && m.reps >= 3 ? 24 : 16;
    if (ph.length <= max) return [ph];
    let best = -Infinity, at = Math.floor(ph.length / 2);
    for (let j = 4; j <= ph.length - 4; j++) {
      const a = notes[ph[j - 1]], b = notes[ph[j]];
      let s = (b.t - a.t) / beatDur;
      const pb = placed[ph[j]];
      if (pb && pb.slot === 0) s += 0.3;
      if (pb && pb.slot === 0 && pb.beat % 4 === 0) s += 0.3;
      if (m && (j - m.start) % m.len === 0) s += 0.4;
      s -= Math.abs(j - ph.length / 2) / ph.length * 0.5; // prefer balanced halves
      if (s > best) { best = s; at = j; }
    }
    return [...split(ph.slice(0, at)), ...split(ph.slice(at))];
  };
  const parts = out.flatMap(split);

  // fold stray single notes into a neighbour unless they carry a gesture of their own
  const res: number[][] = [];
  parts.forEach(ph => {
    const n = notes[ph[0]];
    const gesture = n.bend || n.vib || n.dive || n.trem || n.d > 0.5;
    if (ph.length === 1 && !gesture && res.length) {
      const prev = res[res.length - 1];
      const last = notes[prev[prev.length - 1]];
      if (n.t - (last.t + last.d) < 0.6) { prev.push(ph[0]); return; }
    }
    res.push(ph);
  });
  return res;
}

// ---------------- motifs ----------------

interface Motif { len: number; reps: number; start: number; kind: 'repeat' | 'sequence'; }

export function motifOf(P: number[]): Motif | undefined {
  const n = P.length;
  let best: Motif | undefined, bestCov = 0;
  for (let L = 2; L <= Math.min(8, Math.floor(n / 2)); L++) {
    for (let s = 0; s < L && s + 2 * L <= n; s++) {
      for (const kind of ['repeat', 'sequence'] as const) {
        let reps = 1;
        for (let k = s + L; k + L <= n; k += L) {
          let ok = true;
          for (let j = 0; j < L && ok; j++) {
            if (kind === 'repeat') ok = P[k + j] === P[s + j];
            else ok = j === 0 || P[k + j] - P[k + j - 1] === P[s + j] - P[s + j - 1];
          }
          if (kind === 'sequence' && ok && P[k] === P[s]) ok = false; // that is a repeat
          if (!ok) break;
          reps++;
        }
        if (reps < 2 || (L === 2 && reps < 3)) continue;
        const cov = (reps * L) / n + (kind === 'repeat' ? 0.05 : 0) - L * 0.01;
        if (reps * L >= 0.55 * n && cov > bestCov) { bestCov = cov; best = { len: L, reps, start: s, kind }; }
      }
    }
  }
  return best;
}

function contourShape(P: number[]): 'rise' | 'fall' | 'arch' | 'valley' | 'wave' | 'flat' {
  if (P.length < 2) return 'flat';
  const first = P[0], last = P[P.length - 1];
  const hi = Math.max(...P), lo = Math.min(...P);
  const hiAt = P.indexOf(hi), loAt = P.indexOf(lo);
  const span = hi - lo;
  if (span <= 1) return 'flat';
  const net = last - first;
  if (net >= span * 0.7) return 'rise';
  if (-net >= span * 0.7) return 'fall';
  if (hiAt > 0 && hiAt < P.length - 1 && hi - first >= 2 && hi - last >= 2) return 'arch';
  if (loAt > 0 && loAt < P.length - 1 && first - lo >= 2 && last - lo >= 2) return 'valley';
  return 'wave';
}

const SHAPE_NICK: Record<string, string> = { rise: 'The Rise', fall: 'The Fall', arch: 'The Arch', valley: 'The Valley', wave: 'The Wave', flat: 'The Hover' };

// ---------------- the lesson ----------------

export function buildLesson(tr: Transcription, ov: Overrides = {}): Lesson {
  const tuning = tuningById(tr.settings.tuning);
  let grid = tr.grid;
  if (ov.bpm && Math.abs(ov.bpm - grid.bpm) > 0.05) grid = regrid(grid, ov.bpm, tr.duration);
  if (ov.downbeatShift) grid = { ...grid, downbeat: (((grid.downbeat + ov.downbeatShift) % 4) + 4) % 4 };
  const notes = tr.notes;
  assignFingering(notes, tuning);
  const beatDur = 60 / grid.bpm;
  const placed = quantize(notes, grid);
  // bar-relative beat numbers
  placed.forEach(p => { if (p) p.beat = p.beat; });

  const groups = splitPhrases(notes, placed, beatDur);
  const ends = new Set(groups.map(g => g[g.length - 1]));
  let key = findKey(notes, ends, { tonic: ov.tonic, mode: ov.mode });
  // the harmony settles which of the keys sharing these notes is home, so all three parts agree
  if (ov.tonic === undefined && tr.chords?.length) {
    const r = resolveHome(tr.chords, grid, key.pcWeights, key.tonic, key.quality);
    if (r.tonic !== key.tonic || r.quality !== key.quality) key = findKey(notes, ends, { tonic: r.tonic, mode: ov.mode, quality: r.quality });
  }
  const { tonic, quality } = key;
  const lyd = key.home.id === 'lydian';
  const nameOf = (p: number) => spell(p, tonic, quality, false, lyd);
  const degOf = (p: number) => degreeName(pc(p) - tonic, quality, lyd);
  const minorTonic = quality === 'minor' ? tonic : (tonic + 9) % 12;
  const homeSet = new Set(scaleById(key.home.id).steps.map(s => (tonic + s) % 12));

  const phrases: Phrase[] = groups.map((g, index) => {
    const ns = g.map(i => notes[i]);
    const P = ns.map(n => n.p);
    const hist = pcHistogram(ns);
    const homeFit = fitScale(hist, tonic, scaleById(key.home.id));
    // stay in the home scale unless the phrase clearly lives elsewhere: fewer scales to remember
    const alt = bestScale(hist, tonic, quality, key.home.id);
    const scale: ScaleFit = homeFit.coverage >= 0.75 || alt.coverage - homeFit.coverage < 0.15 ? homeFit : alt;
    const fretted = ns.filter(n => (n.fret ?? 0) > 0 && n.art !== 'tap');
    const frets = fretted.map(n => n.fret!);
    const lo = frets.length ? Math.min(...frets) : 0, hi = frets.length ? Math.max(...frets) : 0;
    const boxInfo = ['minpent', 'majpent', 'blues', 'minhex', 'majblues'].includes(key.home.id)
      ? pentatonicBox(ns.map(n => ({ s: n.str ?? 0, f: n.fret ?? 0 })), minorTonic, tuning) : undefined;
    const techniques = techniqueCounts(ns);
    const motif = motifOf(P);
    const t0 = ns[0].t, t1 = ns[ns.length - 1].t + ns[ns.length - 1].d;
    let speed = 0;
    for (let i = 0; i + 3 < ns.length; i++) speed = Math.max(speed, 3 / Math.max(0.05, ns[i + 3].t - ns[i].t));
    const has = (id: string) => techniques.some(t => t.id === id);
    let diff = speed < 4 ? 1 : speed < 7 ? 2 : speed < 10 ? 3 : speed < 13 ? 4 : 5;
    if (has('tap')) diff += 1;
    if (has('trill') || has('tremolo') || has('dive')) diff += 0.5;
    if (ns.some(n => (n.bend ?? 0) >= 3)) diff += 1; else if (has('bend')) diff += 0.5;
    const jumps = ns.slice(1).filter((n, i) => Math.abs((n.fret ?? 0) - (ns[i].fret ?? 0)) > 5 && n.art !== 'tap' && ns[i].art !== 'tap').length;
    diff += Math.min(1, jumps * 0.25);
    const difficulty = Math.max(1, Math.min(5, Math.round(diff)));
    const chunks = makeChunks(ns, placed.slice(g[0], g[g.length - 1] + 1), motif);
    const rhythm = rhythmCells(placed, g);
    const conf = ns.reduce((s, n) => s + n.conf, 0) / ns.length;
    const strings = [...new Set(ns.map(n => n.str ?? 0))].sort((a, b) => b - a);
    return {
      id: 'p' + ns[0].id, index, name: '', nickname: '',
      noteIdx: g, t0, t1, scale,
      position: { lo, hi, box: boxInfo ? `box ${boxInfo.box}` : undefined },
      degrees: P.map(degOf), names: P.map(nameOf),
      techniques, chunks, rhythm,
      motif: motif ? { ...motif } : undefined,
      echoes: [], difficulty, speed: +speed.toFixed(1),
      insight: [], mnemonics: [], drills: [], variations: [],
      conf: +conf.toFixed(2),
      _strings: strings,
    } as Phrase & { _strings: number[] };
  });

  // echoes: phrases sharing a 4+ note pitch run
  const seqs = phrases.map(ph => ph.noteIdx.map(i => notes[i].p));
  for (let a = 0; a < phrases.length; a++) for (let b = a + 1; b < phrases.length; b++) {
    if (sharesRun(seqs[a], seqs[b], 4)) { phrases[a].echoes.push(b); phrases[b].echoes.push(a); }
  }

  // notes against the chords underneath (when the harmony is known)
  const roles = tr.chords?.length ? noteRoles(notes, tr.chords, c => chordLabel(c, tonic, quality)) : undefined;
  if (roles) for (const ph of phrases) {
    ph.under = ph.noteIdx.map(i => roles[i]?.chord ?? '');
    ph.roles = ph.noteIdx.map(i => roles[i]?.role ?? '');
    ph.fn = ph.noteIdx.map(i => roles[i]?.fn ?? '');
  }

  // names, nicknames, words
  const used = new Map<string, number>();
  const labels = stringLabels(tuning).slice().reverse(); // low -> high
  for (const ph of phrases) {
    const ns = ph.noteIdx.map(i => notes[i]);
    const P = ns.map(n => n.p);
    const [name, nick] = archetype(ph, ns, P);
    const k = (used.get(nick) ?? 0) + 1;
    used.set(nick, k);
    ph.name = name;
    ph.nickname = k === 1 ? nick : `${nick} ${['', '', 'II', 'III', 'IV', 'V', 'VI', 'VII', 'VIII', 'IX', 'X'][k] ?? k}`;
    ph.insight = insights(ph, ns, P, { tonic, quality, homeSet, nameOf, degOf, key, labels, beatDur, placed });
    if (roles) ph.insight.splice(Math.min(3, ph.insight.length), 0, ...chordInsight(ph, ns, ph.noteIdx.map(i => roles[i]), placed, nameOf));
    ph.mnemonics = mnemonics(ph, ns, P, { nameOf, degOf, labels });
    ph.drills = drills(ph, ns, grid.bpm);
    ph.variations = variations(ph, ns, tonic, quality, tuning.strings.length);
  }

  const techniques = techniqueCounts(notes);
  const map = new Map<string, { str: number; fret: number; w: number }>();
  notes.forEach(n => {
    if (n.str === undefined || n.fret === undefined) return;
    const k = n.str + ':' + n.fret;
    const e = map.get(k) ?? { str: n.str, fret: n.fret, w: 0 };
    e.w += Math.min(1, n.d);
    map.set(k, e);
  });
  const frets = notes.filter(n => (n.fret ?? 0) > 0).map(n => n.fret!).sort((a, b) => a - b);
  const span = frets.length ? { lo: frets[Math.floor(frets.length * 0.1)], hi: frets[Math.floor(frets.length * 0.9)] } : { lo: 0, hi: 0 };
  const difficulty = phrases.length ? Math.round(phrases.reduce((s, p) => s + p.difficulty, 0) / phrases.length) : 1;

  const lesson: Lesson = {
    key, tuning, grid, phrases, techniques, overview: [],
    map: [...map.values()], difficulty, span,
  };
  if (partOf(tr.settings) === 'bass' && roles && tr.chords) {
    const motifNotes = phrases.reduce((s2, ph) => s2 + (ph.motif && ph.motif.kind === 'repeat' ? ph.motif.len * ph.motif.reps : 0), 0);
    lesson.groove = analyseGroove(notes, roles, tr.chords, placed, grid.bpm, motifNotes / Math.max(1, notes.length));
  }
  lesson.overview = overview(lesson, tr, placed);
  if (lesson.groove) lesson.overview.splice(1, 0, ...lesson.groove.text);
  return lesson;
}

function sharesRun(a: number[], b: number[], k: number): boolean {
  if (a.length < k || b.length < k) return false;
  const grams = new Set<string>();
  for (let i = 0; i + k <= a.length; i++) grams.add(a.slice(i, i + k).join(','));
  for (let i = 0; i + k <= b.length; i++) if (grams.has(b.slice(i, i + k).join(','))) return true;
  return false;
}

function makeChunks(ns: Note[], placed: Placed[], motif?: Motif): Chunk[] {
  const n = ns.length;
  if (n <= 5) return [{ from: 0, to: n }];
  if (motif) {
    const L = motif.len < 3 ? motif.len * 2 : motif.len;
    const out: Chunk[] = [];
    let s = 0;
    if (motif.start > 0) { out.push({ from: 0, to: motif.start }); s = motif.start; }
    for (; s < n; s += L) out.push({ from: s, to: Math.min(n, s + L) });
    // tiny tail joins the previous chunk
    if (out.length > 1 && out[out.length - 1].to - out[out.length - 1].from < 2) { out[out.length - 2].to = n; out.pop(); }
    return out;
  }
  // beat-aligned chunks of 3..6 notes
  const out: Chunk[] = [];
  let from = 0;
  for (let i = 1; i < n; i++) {
    const size = i - from;
    const onBeat = placed[i] && placed[i].slot === 0;
    if ((size >= 3 && onBeat) || size >= 6) { out.push({ from, to: i }); from = i; }
  }
  if (n - from < 2 && out.length) out[out.length - 1].to = n; else out.push({ from, to: n });
  return out;
}

function archetype(ph: Phrase, ns: Note[], P: number[]): [string, string] {
  const has = (id: string) => ph.techniques.find(t => t.id === id)?.count ?? 0;
  const shape = contourShape(P);
  const net = P[P.length - 1] - P[0];
  const m = ph.motif;
  if (has('dive') && ns.length <= 4) return ['Whammy dive', 'The Dive Bomb'];
  if (has('tap') >= 2) return [net < -3 ? 'Tapping cascade' : 'Tapping triplets', m?.kind === 'repeat' ? 'The Typewriter' : net < -3 ? 'The Waterfall' : 'The Fountain'];
  if (has('tremolo')) return [net > 2 ? 'Tremolo-picked climb' : 'Tremolo-picked line', net > 2 ? 'The Siren' : 'The Hummer'];
  if (m && m.len === 2 && m.reps >= 3 && Math.abs(P[1] - P[0]) <= 3) return ['Trill', 'The Hummingbird'];
  const bends = has('bend') + has('prebend');
  if (bends && (ns.length <= 5 || bends / ns.length >= 0.3)) return [has('release') || has('prebend') ? 'Bend and release' : 'Bend lick', 'The Cry'];
  const openPulls = ns.filter(n => n.fret === 0 && n.art === 'pull').length;
  if (openPulls >= 2) return ['Open-string pull-offs', 'The Ricochet'];
  if (m?.kind === 'repeat') return [`Repeating ${m.len}-note lick`, 'The Loop'];
  if (m?.kind === 'sequence') return [net >= 0 ? 'Rising sequence' : 'Falling sequence', net >= 0 ? 'The Escalator' : 'The Staircase'];
  const counts = new Map<number, number>();
  P.forEach(p => counts.set(p, (counts.get(p) ?? 0) + 1));
  const [pedal, pc2] = [...counts.entries()].sort((a, b) => b[1] - a[1])[0];
  if (P.length >= 6 && pc2 / P.length >= 0.4 && P.filter((p, i) => i % 2 === P.indexOf(pedal) % 2).every(p => p === pedal)) return ['Pedal-point lick', 'The Pedal'];
  if (has('slide') >= 2 || (has('slide') && ns.length <= 4)) return ['Slide lick', 'The Glide'];
  if (ns.length <= 2 && (ns[0].vib || ns[0].d > 0.6)) return ['Singing note', 'The Hold'];
  if (ns.length >= 6 && (shape === 'rise' || shape === 'fall')) return [shape === 'rise' ? 'Scale run up' : 'Scale run down', shape === 'rise' ? 'The Ladder' : 'The Landslide'];
  const sname = scaleById(ph.scale.id).short;
  return [`${sname[0].toUpperCase() + sname.slice(1)} phrase`, SHAPE_NICK[shape]];
}

interface Ctx {
  tonic: number; quality: 'major' | 'minor'; homeSet: Set<number>;
  nameOf: (p: number) => string; degOf: (p: number) => string;
  key: Lesson['key']; labels: string[]; beatDur: number; placed: Placed[];
}

const OUTSIDE_COLOUR: Record<string, string> = {
  '2': 'the 2, a smooth passing step that hints at natural minor or Dorian',
  '6': 'the natural 6, the Dorian "glow"',
  '♭6': 'the ♭6, natural-minor darkness',
  '♭5': 'the ♭5 blue note, tension you pass through',
  '3': 'the major 3rd, a bluesy major/minor rub',
  '7': 'the major 7th, a leading tone pulling up to home',
  '♭2': 'the ♭2, Phrygian menace',
  '♭3': 'the ♭3, a blues "curl" against the major sound',
  '4': 'the 4th, a suspension',
  '♭7': 'the ♭7, the Mixolydian/blues 7th',
};

function insights(ph: Phrase, ns: Note[], P: number[], c: Ctx): string[] {
  const out: string[] = [];
  const sc = scaleById(ph.scale.id);
  const scaleNotes = sc.steps.map(s => c.nameOf(c.tonic + s)).join(' ');
  const usedDeg = [...new Set(P.filter(p => c.homeSet.has(pc(p))).map(p => (pc(p) - c.tonic + 12) % 12))].sort((a, b) => a - b).map(s => degreeName(s, c.quality));
  out.push(`Lives in ${tonicNameKey(c)} ${sc.name} (${scaleNotes}): ${sc.mood}. Here it uses ${fmtList(usedDeg)}.`);

  // outside notes and their job
  const outside = [...new Set(P.filter(p => !new Set(sc.steps.map(s => (c.tonic + s) % 12)).has(pc(p))).map(pc))];
  for (const o of outside.slice(0, 3)) {
    const i = P.findIndex(p => pc(p) === o);
    const prev = P[i - 1], next = P[i + 1];
    const deg = degreeName(o - c.tonic, c.quality);
    let job = 'a colour note';
    if (prev !== undefined && next !== undefined && Math.abs(P[i] - prev) <= 2 && Math.abs(next - P[i]) <= 2 && Math.sign(P[i] - prev) === Math.sign(next - P[i])) job = 'a passing note between two scale notes';
    else if (prev !== undefined && prev === next && Math.abs(P[i] - prev) <= 2) job = 'a neighbour note: step off and straight back';
    else if (next !== undefined && Math.abs(next - P[i]) === 1) job = 'a chromatic approach, a half step into the next note';
    else if (ns[i].bend) job = 'a bend start; the bend lands on a scale note';
    out.push(`${c.nameOf(P[i])} (${deg}) is ${job}: ${OUTSIDE_COLOUR[deg] ?? 'outside the scale'}.`);
  }

  // where it starts and lands
  const first = P[0], lastN = ns[ns.length - 1];
  const lastHeard = lastN.p + (lastN.bend && lastN.bend >= 1 && !lastN.release ? Math.round(lastN.bend) : 0);
  const dl = c.degOf(lastHeard), df = c.degOf(first);
  const role = DEGREE_CHARACTER[dl]?.role ?? '';
  out.push(`Starts on ${df} (${c.nameOf(first)}) and lands on ${dl} (${c.nameOf(lastHeard)}): ${role}.`);

  // the note that rings longest
  const longest = ns.reduce((a, b) => (b.d > a.d ? b : a));
  if (longest !== lastN && longest.d > 0.3) {
    const lp = longest.p + (longest.bend && longest.bend >= 1 && !longest.release ? Math.round(longest.bend) : 0);
    out.push(`The note that rings longest is ${c.degOf(lp)} (${c.nameOf(lp)}): ${DEGREE_CHARACTER[c.degOf(lp)]?.role ?? 'a target'}.`);
  }

  // intervals
  const iv = P.slice(1).map((p, i) => p - P[i]);
  if (iv.length) {
    const steps = iv.filter(x => Math.abs(x) <= 2).length / iv.length;
    const big = iv.reduce((a, b) => (Math.abs(b) > Math.abs(a) ? b : a), 0);
    const leap = Math.abs(big) >= 3 ? ` The widest move is ${withArticle(INTERVAL_NAMES[Math.min(12, Math.abs(big))])} ${big > 0 ? 'up' : 'down'}.` : '';
    out.push(`${Math.round(steps * 100)}% of the moves are steps (2 frets or less).${leap}`);
  }

  // rhythm
  const subs = ph.rhythm.filter(r => r.slots.some(s => s !== null) && r.sub > 1).map(r => r.sub);
  if (subs.length) {
    const freq = new Map<number, number>();
    subs.forEach(s => freq.set(s, (freq.get(s) ?? 0) + 1));
    const dom = [...freq.entries()].sort((a, b) => b[1] - a[1])[0][0];
    const p0 = c.placed[ph.noteIdx[0]];
    const startTxt = !p0 ? '' : p0.slot === 0 ? 'right on the beat' : p0.sub === 2 && p0.slot === 1 ? `on the "and"` : `just after the beat (${['', 'ka', 'di', 'mi'][p0.slot] ?? 'off-beat'})`;
    out.push(`Rhythm: mostly ${SUB_NAMES[dom]}${startTxt ? `, starting ${startTxt}` : ''}.`);
  }

  // position
  if (ph.position.hi > 0) {
    const strs = [...new Set(ns.map(n => n.str ?? 0))].sort((a, b) => b - a).map(s => c.labels[s]);
    const box = ph.position.box ? ` (${ph.position.box} of the minor-pentatonic shapes)` : '';
    out.push(`Position: frets ${ph.position.lo}–${ph.position.hi}${box} on the ${fmtList(strs)} string${strs.length > 1 ? 's' : ''}.`);
  }

  if (ph.motif) {
    const m = ph.motif;
    const cell = P.slice(m.start, m.start + m.len).map(c.nameOf).join('–');
    out.push(m.kind === 'repeat'
      ? `Built from one ${m.len}-note cell (${cell}) played ${m.reps}× in a row: learn the cell and you know ${Math.round((m.len * m.reps * 100) / P.length)}% of the phrase.`
      : `A sequence: the same ${m.len}-note shape (${cell}) moved to new starting notes ${m.reps}×.`);
  }
  if (ph.echoes.length) out.push(`Shares a run of notes with phrase ${fmtList(ph.echoes.map(e => String(e + 1)))}, so learning one helps with the other.`);
  return out;
}

/** Chord-tone targeting: which notes on the beat belong to the chord underneath, where it lands. */
function chordInsight(ph: Phrase, ns: Note[], rs: (NoteRole | undefined)[], placed: Placed[], nameOf: (p: number) => string): string[] {
  const out: string[] = [];
  const known = rs.filter(Boolean).length;
  if (known < Math.max(2, ns.length * 0.5)) return out;
  const chords = [...new Set(rs.filter((r): r is NoteRole => !!r).map(r => r.chord))];
  const onBeat = ph.noteIdx.map((gi, j) => ({ j, p: placed[gi] })).filter(x => x.p && x.p.slot === 0 && rs[x.j]);
  if (onBeat.length >= 2) {
    const ct = onBeat.filter(x => rs[x.j]!.fn === 'ct');
    const roleList = [...new Set(ct.map(x => rs[x.j]!.role))].slice(0, 4);
    out.push(`Over ${fmtList(chords.slice(0, 4))}: ${ct.length} of ${onBeat.length} notes on the beat are chord tones${roleList.length ? ` (${roleList.join(', ')} of the chord underneath)` : ''}${ct.length / onBeat.length >= 0.7 ? ', so the line spells out the harmony' : ct.length / onBeat.length < 0.4 ? ', so the line floats over the harmony with tension notes' : ''}.`);
  }
  const lastR = rs[rs.length - 1], last = ns[ns.length - 1];
  const heard = last.p + (last.bend && last.bend >= 1 && !last.release ? Math.round(last.bend) : 0);
  if (lastR) {
    const roleWord: Record<string, string> = { R: 'root', '8': 'root', '3': '3rd', '♭3': '♭3rd', '5': '5th', '♭7': '♭7th', '7': '7th', '9': '9th', '6': '6th', '4': '4th' };
    out.push(`It ends on the ${roleWord[lastR.role] ?? lastR.role} of ${lastR.chord} (${nameOf(heard)}).`);
  }
  const appr = rs.filter(r => r?.fn === 'appr').length;
  if (appr) out.push(`${appr} approach note${appr === 1 ? '' : 's'} lean${appr === 1 ? 's' : ''} into the next chord by a step.`);
  return out;
}

function tonicNameKey(c: Ctx) { return tonicName(c.tonic, c.quality); }

function mnemonics(ph: Phrase, ns: Note[], P: number[], c: { nameOf: (p: number) => string; degOf: (p: number) => string; labels: string[] }): Mnemonic[] {
  const out: Mnemonic[] = [];
  // 1. degree story: skeleton notes (first, turning points, long notes, last)
  const heard = ns.map(n => n.p + (n.bend && n.bend >= 1 && !n.release ? Math.round(n.bend) : 0));
  const keyIdx = new Set<number>([0, ns.length - 1]);
  heard.forEach((p, i) => {
    if (i > 0 && i < heard.length - 1 && ((p > heard[i - 1] && p > heard[i + 1]) || (p < heard[i - 1] && p < heard[i + 1]))) keyIdx.add(i);
    if (ns[i].d > 0.35) keyIdx.add(i);
  });
  let skel = [...keyIdx].sort((a, b) => a - b).map(i => c.degOf(heard[i]));
  skel = skel.filter((d, i) => i === 0 || d !== skel[i - 1]);
  if (skel.length > 6) skel = [skel[0], ...skel.slice(1, -1).filter((_, i, a) => i % Math.ceil(a.length / 4) === 0), skel[skel.length - 1]];
  const story = skel.map(d => DEGREE_CHARACTER[d]?.name ?? d);
  out.push({ kind: 'story', label: 'Story', text: `${story.join(' → ')}  (${skel.join(' → ')})` });

  // 2. chant: the numbers to sing, compressed by the motif
  const degs = heard.map(c.degOf);
  let chant: string;
  const m = ph.motif;
  if (m && m.kind === 'repeat') {
    const pre = degs.slice(0, m.start), cell = degs.slice(m.start, m.start + m.len), post = degs.slice(m.start + m.len * m.reps);
    chant = [pre.join(' '), `(${cell.join(' ')}) ×${m.reps}`, post.join(' ')].filter(Boolean).join(', then ');
  } else chant = degs.slice(0, 16).join(' ') + (degs.length > 16 ? ' …' : '');
  out.push({ kind: 'chant', label: 'Sing the numbers', text: chant });

  // 3. rhythm words
  const cells = ph.rhythm.filter(r => r.slots.some(s => s !== null)).slice(0, 6);
  if (cells.length) {
    const words = cells.map(r => r.word ?? r.syllables.replace(/ /g, '-')).join(' | ');
    out.push({ kind: 'rhythm', label: 'Say the rhythm', text: words });
  }

  // 4. shape hook
  const fr = ns.filter(n => n.fret !== undefined);
  if (fr.length) {
    const taps = ns.filter(n => n.art === 'tap');
    if (taps.length >= 2) {
      const i = ns.indexOf(taps[0]);
      const cycle = ns.slice(i, i + 3);
      const word: Record<string, string> = { tap: 'tap', pull: 'pull', hammer: 'hammer', pick: 'pick', slide: 'slide', legato: 'hammer' };
      const cyc = cycle.map(n => (n.art === 'tap' ? 'T' : n.art === 'pull' ? 'P' : n.art === 'hammer' ? 'H' : '') + n.fret).join(' ');
      const said = cycle.map(n => word[n.art] ?? n.art).join(', ');
      out.push({ kind: 'shape', label: 'Hand pattern', text: `${cyc} on the ${c.labels[taps[0].str ?? 0]} string: "${said}". The fretting hand stays put; only the tapping finger travels.` });
    } else {
      const fretted = fr.filter(n => n.fret! > 0);
      if (fretted.length) {
        // group consecutive notes into hand positions (a 4-fret window each)
        const pos: { lo: number; hi: number; at: number }[] = [];
        fretted.forEach((n, k) => {
          const g = pos[pos.length - 1];
          if (g && Math.max(g.hi, n.fret!) - Math.min(g.lo, n.fret!) <= 4) { g.lo = Math.min(g.lo, n.fret!); g.hi = Math.max(g.hi, n.fret!); }
          else pos.push({ lo: n.fret!, hi: n.fret!, at: k });
        });
        const merged = pos.filter((g, k) => k === 0 || !(g.lo === pos[k - 1].lo && g.hi === pos[k - 1].hi));
        const firstStr = c.labels[fr[0].str ?? 0];
        const text = merged.length === 1
          ? `One hand position: index finger at fret ${merged[0].lo}${merged[0].hi > merged[0].lo ? `, reaching up to ${merged[0].hi}` : ''}. First note: ${firstStr} string, fret ${fr[0].fret}.`
          : `${merged.length} hand positions: ${merged.slice(0, 3).map(g => g.hi > g.lo ? `frets ${g.lo}–${g.hi}` : `fret ${g.lo}`).join(', then ')}. First note: ${firstStr} string, fret ${fr[0].fret}.`;
        out.push({ kind: 'shape', label: 'Hand map', text });
      } else out.push({ kind: 'shape', label: 'Hand map', text: `Open strings, starting on the ${c.labels[fr[0].str ?? 0]} string.` });
    }
  }

  // 5. signature interval
  const iv = P.slice(1).map((p, i) => p - P[i]).filter(x => Math.abs(x) >= 3 && Math.abs(x) <= 12);
  if (iv.length) {
    const freq = new Map<number, number>();
    iv.forEach(x => freq.set(x, (freq.get(x) ?? 0) + 1));
    const sig = [...freq.entries()].sort((a, b) => b[1] - a[1] || Math.abs(b[0]) - Math.abs(a[0]))[0][0];
    const s = Math.abs(sig), song = INTERVAL_SONGS[s];
    const cue = sig > 0 ? song?.up : song?.down ?? song?.up;
    out.push({ kind: 'interval', label: 'Signature leap', text: `${INTERVAL_NAMES[s]} ${sig > 0 ? 'up' : 'down'}${cue ? `: sounds like ${cue}` : ''}. On the neck: ${intervalShape(sig, c.labels.length >= 6)}.` });
  }
  return out;
}

function mode(a: number[]): number {
  const f = new Map<number, number>();
  a.forEach(x => f.set(x, (f.get(x) ?? 0) + 1));
  return [...f.entries()].sort((x, y) => y[1] - x[1])[0][0];
}

function drills(ph: Phrase, ns: Note[], bpm: number): string[] {
  const out: string[] = [];
  const slow = Math.max(40, Math.round(bpm * 0.5));
  const has = (id: string) => ph.techniques.some(t => t.id === id);
  const bendNote = ns.find(n => n.bend && !n.prebend);
  if (bendNote && bendNote.fret !== undefined) {
    const target = bendNote.fret + Math.round(bendNote.bend!);
    out.push(`Pitch-match the bend: play fret ${target} (the target), then bend fret ${bendNote.fret} until the two sound identical. Five times with the reference, five without.`);
  }
  const pre = ns.find(n => n.prebend);
  if (pre && pre.fret !== undefined) out.push(`Silent pre-bend: bend fret ${pre.fret} up ${bendWord(pre.bend!)} without picking, check it against fret ${pre.fret + Math.round(pre.bend!)}, then pick and release.`);
  const v = ns.find(n => n.vib);
  if (v && v.fret !== undefined) {
    const perBeat = v.vib ? Math.max(2, Math.round((v.vib.rate * 60) / bpm)) : 4;
    out.push(`Vibrato clock: hold fret ${v.fret} and pulse ${perBeat} wobbles per beat at ${bpm} BPM (the recording's rate is about ${v.vib!.rate} per second, ${v.vib!.depth >= 0.6 ? 'wide' : 'narrow'}).`);
  }
  if (has('tap')) {
    const t = ns.find(n => n.art === 'tap')!;
    const i = ns.indexOf(t);
    const cyc = ns.slice(i, i + 3).map(n => n.fret).join('-');
    out.push(`Tapping loop: ${cyc} as triplets at ${slow} BPM, 3 notes per click. Mute the lower strings with the fretting-hand palm; add speed only when every note is equally loud.`);
  }
  if ((has('hammer') || has('pull')) && !has('tap')) out.push(`Legato evenness: play the hammer/pull pairs as 16ths at ${slow} BPM; the hammered and pulled notes should be as loud as the picked ones.`);
  if (has('slide')) out.push('Slide landing: slide into the target and stop exactly on the click; no extra noise, no overshoot.');
  if (has('tremolo')) out.push(`Tremolo stamina: pick one note as fast, even strokes for 4 beats, rest 4, five rounds at ${slow} BPM, then move up 10 BPM.`);
  if (has('dive')) out.push('Dive control: dive over exactly one beat and come back over one beat; mute the other strings so only one note sings.');
  if (has('harmonic')) out.push('Harmonic hunt: choke up on the pick so the thumb grazes the string. Slide your picking spot between the neck and bridge pickups until the squeal pops out.');
  if (!out.length) out.push(`Chunk drill: loop each chunk at ${slow} BPM until 3 clean takes in a row, then join two chunks.`);
  return out;
}

const bendWord = (b: number) => (b >= 2.75 ? 'a step and a half' : b >= 1.75 ? 'a whole step' : b >= 0.75 ? 'a half step' : 'a quarter step');

function variations(ph: Phrase, ns: Note[], tonic: number, quality: 'major' | 'minor', strings: number): string[] {
  const out: string[] = [];
  const dir = (ph.position.lo || 12) > 12 ? -12 : 12;
  if (ph.position.hi > 0 && strings >= 4) out.push(`Same notes, new place: play it ${Math.abs(dir)} frets ${dir < 0 ? 'lower' : 'higher'} (same shape, one octave ${dir < 0 ? 'down' : 'up'}).`);
  const other = quality === 'minor' ? (tonic === 9 ? 4 : 9) : (tonic === 7 ? 0 : 7);
  const shift = ((other - tonic + 18) % 12) - 6;
  out.push(`New key: move the whole shape ${Math.abs(shift)} fret${Math.abs(shift) === 1 ? '' : 's'} ${shift > 0 ? 'up' : 'down'} to play it in ${tonicName(other, quality)} ${quality}. Same fingering, new key.`);
  out.push(ph.rhythm.some(r => r.sub === 3 || r.sub === 6) ? 'Rhythm swap: play the same notes as straight 16ths. The accents land on different notes and it becomes a new lick.' : 'Rhythm swap: play the same notes as triplets. The accents land on different notes and it becomes a new lick.');
  out.push('Call and answer: play the phrase, then make up a 2-beat reply that ends on the root. Do this three times without repeating a reply.');
  if (ns.length >= 4) out.push('Cut it down: play only the first and last two notes, keeping the rhythm. That skeleton is the musical idea; everything else decorates it.');
  return out;
}

function overview(L: Lesson, tr: Transcription, placed: Placed[]): string[] {
  const k = L.key;
  const tn = tonicName(k.tonic, k.quality);
  const sc = scaleById(k.home.id);
  const out: string[] = [];
  out.push(`Tonal centre: ${tn} ${k.quality}. Home scale: ${tn} ${sc.name}, which covers ${Math.round(k.home.coverage * 100)}% of the playing (by duration).`);
  if (sc.steps.length === 7) {
    const pentId = k.quality === 'minor' ? 'minpent' : 'majpent';
    const core = fitScale(k.pcWeights, k.tonic, scaleById(pentId));
    const extra = sc.steps.filter(st => !scaleById(pentId).steps.includes(st)).map(st => `${spell(k.tonic + st, k.tonic, k.quality)} (${degreeName(st, k.quality)})`);
    out.push(`Its core is the ${tn} ${scaleById(pentId).name} (${Math.round(core.coverage * 100)}% of the playing); ${fmtList(extra)} add the ${sc.short} colour.`);
  }
  if (k.home.outside.length) {
    const outs = k.home.outside.slice(0, 4).map(o => `${spell(o, k.tonic, k.quality)} (${degreeName(o - k.tonic, k.quality)})`);
    out.push(`Colour notes outside the home scale: ${fmtList(outs)}.`);
  }
  if ([1, 3, 6, 8, 10].includes(k.tonic) && tr.settings.tuning === 'std' && tr.settings.instrument === 'guitar') {
    out.push(`Many recordings in ${tn} are played in half-step-down tuning (Van Halen, Hendrix, SRV, Slash). If the tab looks awkward, switch the tuning to E♭: the shapes often become familiar boxes.`);
  }
  if (tr.settings.tuning === 'eb') out.push(`Tab is for half-step-down tuning. On a guitar in standard tuning the same frets work too, a half step higher than the record.`);
  if (Math.abs(tr.tuningCents) >= 12) out.push(`The recording sits ${Math.abs(tr.tuningCents)} cents ${tr.tuningCents > 0 ? 'sharp' : 'flat'} of A440: tune ${tr.tuningCents > 0 ? 'up' : 'down'} by that much to play along in tune.`);
  const tech = L.techniques.filter(t => t.id !== 'pick').slice(0, 7).map(t => plural(t.count, TECHNIQUES[t.id]?.label ?? t.id).replace(/vibratos$/, 'vibratos'));
  if (tech.length) out.push(`Techniques heard: ${fmtList(tech)}.`);
  const trip = tripletShare(placed.filter(Boolean));
  out.push(`Tempo about ${Math.round(L.grid.bpm)} BPM, ${trip > 0.5 ? 'with a triplet/sextuplet feel in the fast runs' : trip > 0.25 ? 'mixing straight 16ths with triplet runs' : 'mostly straight 8ths and 16ths'}.`);
  if (L.span.hi > 0) out.push(`Most of the playing sits between frets ${L.span.lo} and ${L.span.hi}.`);
  const hardest = L.phrases.reduce((a, b) => (b.difficulty > a.difficulty ? b : a), L.phrases[0]);
  if (hardest) out.push(`Hardest moment: phrase ${hardest.index + 1}, "${hardest.nickname}" (${hardest.name.toLowerCase()}, difficulty ${hardest.difficulty}/5).`);
  return out;
}

/** Suggested learning order: easy wins first, but keep neighbours close (context helps memory). */
export function studyOrder(L: Lesson): number[] {
  return L.phrases.map((p, i) => ({ i, k: p.difficulty * 10 + i * 0.5 })).sort((a, b) => a.k - b.k).map(x => x.i);
}

export { stringLabels };

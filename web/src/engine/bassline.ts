// Notes against the chords. For every note: the chord underneath and what the note does there
// (root, 3rd, 5th, octave; or a chromatic approach, a passing or a neighbour note). For a bass
// line, the groove as a whole: which archetype it is, how often it lands the root on the chord
// change, how it walks into the next chord, plus drills and memory hooks for the hands.

import type { Chord, Groove, Mnemonic, Note } from './types.ts';
import { chordAtTime, chordTones } from './chords.ts';
import type { Placed } from './rhythm.ts';

export interface NoteRole {
  chord: string;          // chord name underneath
  key: string;            // "root:q" of that chord
  role: string;           // interval over the chord root: R, ♭3, 3, 5, ♭7, 8 ...
  fn: 'ct' | 'appr' | 'pass' | 'nb' | 'col'; // chord tone, approach, passing, neighbour, colour
}

const ROLE = ['R', '♭9', '9', '♭3', '3', '4', '♭5', '5', '♭6', '6', '♭7', '7'];
const pcOf = (p: number) => ((Math.round(p) % 12) + 12) % 12;

/** What each note does over the chord underneath (undefined where there is no chord). */
export function noteRoles(notes: Note[], chords: Chord[], name: (c: Chord) => string): (NoteRole | undefined)[] {
  const under = notes.map(n => chordAtTime(chords, n.t + 0.03));
  const isCT = (n: Note, c: Chord | undefined) => !!c && chordTones(c.root, c.q).includes(pcOf(n.p));
  // lowest root heard under each chord span, so higher roots read as octaves
  const lowRoot = new Map<Chord, number>();
  notes.forEach((n, i) => {
    const c = under[i];
    if (c && pcOf(n.p) === c.root) lowRoot.set(c, Math.min(lowRoot.get(c) ?? Infinity, Math.round(n.p)));
  });
  return notes.map((n, i) => {
    const c = under[i];
    if (!c) return undefined;
    const iv = (pcOf(n.p) - c.root + 12) % 12;
    let role = ROLE[iv];
    if (iv === 0 && Math.round(n.p) >= (lowRoot.get(c) ?? Infinity) + 12) role = '8';
    let fn: NoteRole['fn'] = 'col';
    if (isCT(n, c)) fn = 'ct';
    else {
      const prev = notes[i - 1], next = notes[i + 1];
      const nc = next ? under[i + 1] : undefined;
      const gapOk = next && next.t - (n.t + n.d) < 0.3;
      if (next && gapOk && Math.abs(next.p - n.p) <= 2 && isCT(next, nc) && nc !== c) fn = 'appr';
      else if (prev && next && gapOk && isCT(prev, under[i - 1]) && isCT(next, nc) && Math.abs(n.p - prev.p) <= 2 && Math.abs(next.p - n.p) <= 2 && Math.sign(n.p - prev.p) === Math.sign(next.p - n.p)) fn = 'pass';
      else if (prev && next && prev.p === next.p && Math.abs(n.p - prev.p) <= 2) fn = 'nb';
    }
    return { chord: name(c), key: `${c.root}:${c.q}`, role, fn };
  });
}

const ARCHETYPES: Record<string, { nickname: string; about: string }> = {
  pump: { nickname: 'The Train', about: 'steady eighth-note roots, driving like train wheels. Punk, rock and pop run on it' },
  anchor: { nickname: 'The Anchor', about: 'long roots that hold the floor under the chords' },
  r5: { nickname: 'The Seesaw', about: 'root and fifth taking turns, from country two-beat to rock' },
  r58: { nickname: 'The L-shape', about: 'root, fifth and octave: one hand shape that fits every chord' },
  octave: { nickname: 'The Disco Bounce', about: 'root and octave jumping, the disco and funk staple' },
  walk: { nickname: 'The Walk', about: 'a note on every beat, stepping through chord tones into the next chord, the jazz and blues way' },
  riff: { nickname: 'The Riff', about: 'a repeating figure that is a hook in itself' },
  melodic: { nickname: 'The Singer', about: 'a line with its own tune over the chords' },
};

/** The bass line as a whole. `placed` comes from quantize(notes, grid). */
export function analyseGroove(notes: Note[], roles: (NoteRole | undefined)[], chords: Chord[], placed: Placed[], bpm: number, motifShare: number): Groove | undefined {
  const idx = notes.map((_, i) => i).filter(i => roles[i]);
  if (idx.length < 8) return undefined;
  const count = (pred: (r: NoteRole) => boolean) => idx.filter(i => pred(roles[i]!)).length / idx.length;
  const share: Record<string, number> = {};
  for (const i of idx) share[roles[i]!.role] = (share[roles[i]!.role] ?? 0) + 1 / idx.length;
  const R = share.R ?? 0, F = share['5'] ?? 0, O = share['8'] ?? 0;
  const chordToneShare = count(r => r.fn === 'ct');
  const approaches = idx.filter(i => roles[i]!.fn === 'appr');
  const chromatic = approaches.filter(i => notes[i + 1] && Math.abs(notes[i + 1].p - notes[i].p) === 1).length;
  const below = approaches.filter(i => notes[i + 1] && notes[i + 1].p > notes[i].p).length;
  // root on the change: the first note within an eighth of each chord change
  const beatDur = 60 / bpm;
  const changes = chords.filter((c, k) => c.q !== 'N' && k > 0 && (chords[k - 1].q === 'N' || chords[k - 1].root !== c.root || chords[k - 1].q !== c.q));
  let landed = 0, judged = 0;
  for (const c of changes) {
    const n = notes.find(x => x.t >= c.t - beatDur * 0.25 && x.t < c.t + beatDur * 0.5);
    if (!n) continue;
    judged++;
    if (pcOf(n.p) === c.root) landed++;
  }
  const span = notes[notes.length - 1].t + notes[notes.length - 1].d - notes[0].t;
  const perBeat = notes.length / Math.max(1, span / beatDur);
  const onBeat = placed.filter(p => p && p.slot === 0).length / Math.max(1, placed.filter(Boolean).length);
  const steps = notes.slice(1).filter((n, i) => Math.abs(n.p - notes[i].p) <= 2 && n.p !== notes[i].p).length / Math.max(1, notes.length - 1);

  let kind = 'melodic';
  if (R + O >= 0.7 && O >= 0.25) kind = 'octave';
  else if (R >= 0.7) kind = perBeat >= 1.5 ? 'pump' : 'anchor';
  else if (R + F + O >= 0.7 && O >= 0.1 && F >= 0.1) kind = 'r58';
  else if (R + F >= 0.7 && F >= 0.2) kind = 'r5';
  else if (perBeat >= 0.8 && perBeat <= 1.4 && steps >= 0.45 && chordToneShare >= 0.45) kind = 'walk';
  else if (motifShare >= 0.6) kind = 'riff';
  const arch = ARCHETYPES[kind];
  const bars = Math.max(1, span / (4 * beatDur));
  const withAppr = approaches.length / bars >= 0.25;
  const name = arch.nickname + (withAppr ? ' with approach notes' : '');

  const pct = (v: number) => `${Math.round(v * 100)}%`;
  const text: string[] = [];
  text.push(`Groove: ${name}, ${arch.about}.`);
  if (judged) text.push(`Lands the root on ${landed} of ${judged} chord changes (${pct(landed / judged)}): ${landed / judged >= 0.75 ? 'the bass is telling everyone where the harmony is' : 'it often lands elsewhere, which makes the harmony feel lighter or more restless'}.`);
  const top = Object.entries(share).sort((a, b) => b[1] - a[1]).slice(0, 4).map(([r, v]) => `${r} ${pct(v)}`);
  text.push(`Notes over the chord: ${top.join(', ')}. Chord tones make up ${pct(chordToneShare)} of the notes.`);
  if (approaches.length) text.push(`${approaches.length} approach note${approaches.length === 1 ? '' : 's'}${chromatic ? ` (${chromatic} chromatic, a half step away)` : ''}, mostly from ${below >= approaches.length / 2 ? 'below' : 'above'}: the line leans into each new chord instead of jumping to it.`);
  text.push(`About ${perBeat.toFixed(1)} notes per beat, ${pct(onBeat)} of them on the beat${onBeat < 0.5 ? ': a syncopated line, so feel the offbeats' : ''}.`);

  const drills: string[] = [];
  const slow = Math.max(50, Math.round(bpm * 0.6));
  drills.push(`Roots first: play only the root of each chord on beat 1 and let it ring for the whole bar, at ${slow} BPM. Then roots on every beat. Then the real line.`);
  if (kind === 'r58' || kind === 'r5' || kind === 'octave') drills.push(`Shape walk: play root, 5th and octave of every chord in the loop as quarter notes at ${slow} BPM without looking. The shape never changes; only its starting fret does.`);
  if (approaches.length) drills.push(`Approach game: on the last eighth of each bar, play the fret just below the next chord's root, then land the root on beat 1. Say "and ONE" as you go.`);
  if (kind === 'pump') drills.push(`Train stamina: steady eighths on one root for a full minute at ${bpm} BPM, every note the same length and volume. Alternate two fingers (or strict down-picks with a pick).`);
  if (kind === 'walk') drills.push(`Walking recipe: beat 1 root, beats 2 and 3 chord tones or scale steps, beat 4 a half step from the next root. Make up a new walk through the loop each pass.`);
  drills.push(`Lock with the drums: loop a section at 70% speed and play only the notes that hit with the kick drum. Then add the rest without losing that lock.`);
  drills.push('Note length: let the fretting fingers lift slightly to stop each note exactly where the next one starts. Short notes groove; smeared notes blur the kick.');

  const mnemonics: Mnemonic[] = [];
  mnemonics.push({ kind: 'shape', label: 'Root–5th–octave', text: 'From any root: the 5th is one string up and two frets higher; the octave is two strings up and two frets higher. One shape, every chord.' });
  if (approaches.length) mnemonics.push({ kind: 'story', label: 'Approach notes', text: 'Like a car slowing into a parking spot: arrive at the new root from one fret below (or above) instead of dropping in from the sky.' });
  mnemonics.push({ kind: 'chant', label: 'Say the roles', text: idx.slice(0, 8).map(i => roles[i]!.fn === 'appr' ? '→' : roles[i]!.role).join(' ') });
  return {
    archetype: kind, name, about: arch.about,
    rootOnChange: judged ? +(landed / judged).toFixed(2) : 0,
    chordTones: +chordToneShare.toFixed(2),
    approaches: approaches.length, chromatic,
    perBeat: +perBeat.toFixed(2), onBeat: +onBeat.toFixed(2),
    roles: Object.fromEntries(Object.entries(share).map(([k, v]) => [k, +v.toFixed(2)])),
    text, drills, mnemonics,
  };
}

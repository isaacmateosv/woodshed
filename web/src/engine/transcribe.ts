// Audio -> Transcription. Pure function over a mono Float32Array; runs in a Web Worker or Node.
// The part decides what is followed: the lead line, the bass line, or the chords and strums.

import { tuningById } from './fretboard.ts';
import { biquad } from './dsp.ts';
import { analyseFrames, defaultParams, defaultTrackOptions, dropAccompaniment, extendTails, filterContours, preferSubOctave, trackLead } from './pitch.ts';
import { refineArticulation, segment } from './notes.ts';
import { trackBeats } from './tempo.ts';
import { checkHeldGrip, downbeatFromChords, recognizeChords } from './chords.ts';
import { detectStrums, strumCandidates } from './strums.ts';
import { CONTOUR_STEP, partOf, type Settings, type Transcription } from './types.ts';

export const ANALYSIS_SR = 22050;

export interface TranscribeInput {
  samples: Float32Array;   // mono, ANALYSIS_SR
  settings: Settings;
  title: string;
  id: string;
}

export type ProgressFn = (stage: string, frac: number) => void;

/**
 * A pluck landing with a strum can pull the pitch track off for 30-40 ms before it settles. That
 * blip is the attack of the note after it, not a note of its own: fold it in.
 */
export function mergeAttackBlips(notes: Transcription['notes']): number {
  let merged = 0;
  for (let i = 0; i + 1 < notes.length; i++) {
    const a = notes[i], b = notes[i + 1];
    if (a.locked || b.locked) continue;
    if (a.d < 0.06 && b.t - (a.t + a.d) < 0.025 && b.d > 2 * a.d) {
      const lead = b.t - a.t;
      b.t = a.t;
      b.d = +(b.d + lead).toFixed(4);
      b.art = a.art === 'tap' || a.art === 'hammer' || a.art === 'pull' ? 'pick' : a.art;
      if (b.cont) b.cont = [...new Array(Math.round(lead / 0.02)).fill(0), ...b.cont];
      b.vel = Math.max(a.vel, b.vel);
      notes.splice(i, 1);
      i--;
      merged++;
    }
  }
  return merged;
}

/**
 * Bass: the long analysis window smears an instant note change into a ~90 ms glide, which reads
 * as a bend. A one- or two-semitone "bend" that settles and stays is a new note on a bass.
 */
export function splitBassBends(notes: Transcription['notes']): number {
  let split = 0;
  for (let i = 0; i < notes.length; i++) {
    const n = notes[i];
    if (!n.bend || n.prebend || n.release || !n.cont || n.locked) continue;
    const b = Math.round(n.bend);
    if (b < 1 || b > 2) continue;
    const k = n.cont.findIndex(v => v >= b * 0.5);
    if (k <= 0 || k >= n.cont.length - 2) continue;
    const ts = n.t + k * CONTOUR_STEP;
    const second: Transcription['notes'][number] = { ...n, id: n.id + 's', t: +ts.toFixed(4), d: +(n.t + n.d - ts).toFixed(4), p: n.p + b, art: 'pick', cont: n.cont.slice(k).map(v => +(v - b).toFixed(2)) };
    delete second.bend;
    delete second.slideIn;
    n.d = +(ts - n.t).toFixed(4);
    n.cont = n.cont.slice(0, k);
    delete n.bend;
    delete n.vib;
    delete n.slideOut;
    notes.splice(i + 1, 0, second);
    split++;
  }
  return split;
}

export function transcribe(input: TranscribeInput, progress: ProgressFn = () => {}): Transcription {
  const { settings } = input;
  const part = partOf(settings);
  const x0 = input.samples.slice();
  let pk = 0;
  for (let i = 0; i < x0.length; i++) pk = Math.max(pk, Math.abs(x0[i]));
  if (pk > 0) for (let i = 0; i < x0.length; i++) x0[i] /= pk;
  // keep the low end for the bass line and the chords' bass notes; cut it for a lead line
  const xLow = x0.slice();
  biquad(xLow, 'highpass', 30, ANALYSIS_SR);
  const xPitch = part === 'bass' ? xLow : x0;
  const lowest = tuningById(settings.tuning).strings[0];
  const cut = lowest < 38 ? 0.85 * 440 * 2 ** ((lowest - 69) / 12) : 90;
  if (part !== 'bass') biquad(xPitch, 'highpass', cut, ANALYSIS_SR);

  const instrument = part === 'bass' ? 'bass' : 'guitar';
  const params = { ...defaultParams(instrument, ANALYSIS_SR), salience: part !== 'rhythm' };
  params.midiLo = Math.min(params.midiLo, lowest - 1);
  const listen = part === 'rhythm' ? 'Listening for attacks' : 'Listening to the spectrum';
  progress(listen, 0);
  const fd = analyseFrames(xPitch, params, f => progress(listen, f * (part === 'rhythm' ? 0.4 : 0.65)));
  const hop = params.hop / params.sr, t0 = params.win / 2 / params.sr;
  progress('Feeling the beat', 0.66);
  const grid = trackBeats(fd.flux, fd.fluxLow, hop, t0);
  const duration = x0.length / ANALYSIS_SR;

  let notes: Transcription['notes'] = [];
  let tuningCents = 0;
  let contour: Transcription['contour'];
  if (part !== 'rhythm') {
    progress(part === 'bass' ? 'Following the bass line' : 'Following the lead line', 0.7);
    const tr = trackLead(fd, defaultTrackOptions);
    if (part === 'bass') preferSubOctave(fd, tr);
    filterContours(tr, 8, 0.22);
    dropAccompaniment(tr, hop, part === 'bass' ? 'above' : 'below');
    extendTails(fd, tr);
    progress('Finding notes and techniques', 0.8);
    const seg = segment({ midi: tr.midi, energy: tr.energy, bright: tr.bright, strength: tr.strength, flux: fd.flux, hop, t0 });
    if (part === 'lead') {
      // Short, weak fragments need upper partials of the tracked pitch (see Rust clean_lead).
      const frame = (t: number) => Math.max(0, Math.round((t - t0) / hop));
      seg.notes = seg.notes.filter((n, i, notes) => {
        const a = notes[i - 1], b = notes[i + 1];
        // Falling pitch overshoot before the next attack (Rust reject_pitch_spurs).
        if (a && b && n.art === 'legato' && !n.locked && !n.bend && !n.slideIn && !n.slideOut && !n.trem
          && n.d < 0.045 && n.conf < 0.55 && Math.min(a.d, b.d) >= 0.12 && Math.min(a.conf, b.conf) >= 0.6
          && Math.abs(n.p - a.p) === 1 && b.p - a.p === a.p - n.p
          && Math.abs(n.t - a.t - a.d) < 0.03 && Math.abs(b.t - n.t - n.d) < 0.03
          && (seg.evidence.get(n.id)?.rise ?? 1) <= 0 && (seg.evidence.get(b.id)?.rise ?? 0) >= 3) return false;
        if (n.locked || n.conf >= 0.3 || n.d >= 0.1 || n.bend || n.art === 'slide' || n.slideIn || n.slideOut) return true;
        const peak = (v: Float32Array) => Math.max(...v.subarray(frame(n.t), frame(n.t + n.d)));
        return n.p >= lowest && peak(tr.bright) >= peak(tr.energy) - 15;
      });
    }
    refineArticulation(seg.notes, seg.evidence);
    if (part === 'bass') {
      // no whammy bar on a bass: a long fall is a slide down
      for (const n of seg.notes) if (n.dive) { delete n.dive; n.slideOut = 'down'; }
      mergeAttackBlips(seg.notes);
      splitBassBends(seg.notes);
      for (const n of seg.notes) if (n.art === 'tap') n.art = 'hammer';
    }
    notes = seg.notes;
    tuningCents = seg.tuningCents;
    const step = 4, data: number[] = [];
    for (let t = 0; t < seg.corrected.length; t += step) {
      const v = seg.corrected[t];
      data.push(Number.isNaN(v) ? 0 : Math.round(v * 100));
    }
    contour = { hop: hop * step, data };
  }

  progress('Hearing the harmony', 0.88);
  const chords = recognizeChords(xLow, ANALYSIS_SR, grid, duration);
  // the harmony knows where the bar starts better than the kick does
  const db = downbeatFromChords(grid, chords);
  if (db !== undefined) grid.downbeat = db;

  let strums: Transcription['strums'];
  if (part === 'rhythm') {
    checkHeldGrip(xLow, ANALYSIS_SR, chords, tuningById(settings.tuning));
    progress('Finding the strums', 0.94);
    strums = detectStrums(x0, ANALYSIS_SR, chords, strumCandidates(fd.fluxMid, hop, t0));
  }
  progress('Done', 1);
  return {
    v: 1,
    id: input.id,
    title: input.title,
    created: Date.now(),
    settings: { ...settings, part, instrument },
    duration,
    tuningCents,
    grid,
    notes,
    contour,
    chords,
    strums,
  };
}

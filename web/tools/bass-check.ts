// Renders the demo bass line over the strummed loop and drums, transcribes it as the bass part,
// and prints note accuracy plus the bass lesson.
import { demoChords, demoStrums, demoBacking, demoBassLine } from '../src/engine/demo.ts';
import { renderStrums } from '../src/engine/strumsynth.ts';
import { renderNotes } from '../src/engine/synth.ts';
import { tuningById } from '../src/engine/fretboard.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import { buildLesson } from '../src/engine/lesson.ts';
const chords = demoChords();
const line = demoBassLine(chords);
const end = chords[chords.length - 1].t + chords[chords.length - 1].d + 1;
const bass = renderNotes(line, { sr: ANALYSIS_SR, from: 0, to: end, sustainDb: 20, drive: 0, instrument: 'bass' });
const audio = new Float32Array(bass.length);
for (let i = 0; i < audio.length; i++) audio[i] = bass[i];
if (process.argv.includes('--band')) {
  const g = renderStrums(chords, demoStrums(chords), tuningById('std'), { sr: ANALYSIS_SR, from: 0, to: end });
  const d = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR);
  // drums only from the backing: high-passed noise bursts and kick; its own bass line is part of it, so mute it by subtracting nothing
  for (let i = 0; i < audio.length; i++) audio[i] += 0.5 * (g[i] ?? 0) + 0.3 * (d[i] ?? 0);
}
const tr = transcribe({ samples: audio, settings: { part: 'bass', instrument: 'bass', tuning: 'bass', channel: 'mix', start: 0, end: 0 }, title: 'bass', id: 'b' });
const got = tr.notes;
const used = new Set<number>();
let hit = 0;
for (const t of line) { const j = got.findIndex((g, k) => !used.has(k) && Math.abs(g.t - t.t) < 0.06 && g.p === t.p); if (j >= 0) { used.add(j); hit++; } }
const p = hit / Math.max(1, got.length), r = hit / line.length;
console.log(`notes truth ${line.length}, got ${got.length}, hit ${hit}: P ${p.toFixed(2)} R ${r.toFixed(2)} F1 ${(2 * p * r / (p + r || 1)).toFixed(2)}`);
const misses = line.filter(t => !got.some(g => Math.abs(g.t - t.t) < 0.06 && g.p === t.p));
console.log('missed:', misses.slice(0, 12).map(n => `${n.t.toFixed(2)}:${n.p}`).join(' '));
console.log('extra:', got.filter((g, k) => !used.has(k)).slice(0, 12).map(n => `${n.t.toFixed(2)}:${n.p}(${n.d.toFixed(2)})`).join(' '));
const L = buildLesson(tr);
console.log('KEY', L.key.tonic, L.key.quality, 'phrases', L.phrases.length);
console.log('GROOVE', JSON.stringify({ ...L.groove, text: undefined, drills: undefined, mnemonics: undefined }));
console.log('OVERVIEW\n - ' + L.overview.join('\n - '));
console.log('GROOVE MNEMONICS\n - ' + (L.groove?.mnemonics ?? []).map(m => m.label + ': ' + m.text).join('\n - '));
console.log('GROOVE DRILLS\n - ' + (L.groove?.drills ?? []).join('\n - '));
const ph = L.phrases[0];
if (ph) { console.log('PHRASE 1', ph.names.join(' '), '|', ph.roles?.join(' '), '|', ph.under?.join(' ')); console.log(' - ' + ph.insight.join('\n - ')); }
console.log('FINGERING', tr.notes.slice(0, 12).map(n => `${n.str}:${n.fret}`).join(' '));
const NAMES = ['C', 'C#', 'D', 'Eb', 'E', 'F', 'F#', 'G', 'Ab', 'A', 'Bb', 'B'];
console.log('CHORDS', (tr.chords ?? []).map(c => `${c.t.toFixed(2)} ${c.q === 'N' ? 'N' : NAMES[c.root] + c.q}${c.bass !== undefined ? '/' + NAMES[c.bass] : ''}`).join(' | '));
console.log('GRID', tr.grid.bpm, 'downbeat', tr.grid.downbeat, tr.grid.beats.slice(0, 5));
console.log('NOTES', tr.notes.slice(0, 16).map(n => `${n.t.toFixed(2)}:${n.p}:${n.art}`).join(' '));
console.log('AROUND 7.3', tr.notes.filter(n => n.t > 7.0 && n.t < 8.4).map(n => JSON.stringify({ t: n.t, d: n.d, p: n.p, art: n.art, bend: n.bend, slideIn: n.slideIn, slideOut: n.slideOut, release: n.release })).join('\n'));

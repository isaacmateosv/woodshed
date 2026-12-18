// Renders the demo chord loop, transcribes it as the rhythm part, and prints chord accuracy.
import { demoChords, demoStrums, demoChordBass, demoBacking } from '../src/engine/demo.ts';
import { renderStrums } from '../src/engine/strumsynth.ts';
import { tuningById } from '../src/engine/fretboard.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import { CHORD_TYPES } from '../src/engine/chords.ts';
const NAMES = ['C', 'C#', 'D', 'Eb', 'E', 'F', 'F#', 'G', 'Ab', 'A', 'Bb', 'B'];
const nm = (c: { root: number; q: string }) => c.q === 'N' ? 'N' : NAMES[c.root] + (CHORD_TYPES.find(t => t.q === c.q)?.suffix ?? '');
const truth = demoChords();
const end = truth[truth.length - 1].t + truth[truth.length - 1].d + 1;
const audio = renderStrums(truth, demoStrums(truth), tuningById('std'), { sr: ANALYSIS_SR, from: 0, to: end });
if (process.argv.includes('--band')) {
  const b = demoChordBass(ANALYSIS_SR, audio.length / ANALYSIS_SR, truth);
  const d = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR);
  for (let i = 0; i < audio.length; i++) audio[i] += (b[i] ?? 0) + 0.6 * (d[i] ?? 0) - 0.6 * 0; // drums+bass of the other demo add noise
}
if (process.argv.includes('--lead')) {
  const { renderNotes } = await import('../src/engine/synth.ts');
  const { demoNotes } = await import('../src/engine/demo.ts');
  const l = renderNotes(demoNotes(0.4), { sr: ANALYSIS_SR, tuning: tuningById('std') } as never);
  for (let i = 0; i < audio.length; i++) audio[i] += 0.5 * (l[i] ?? 0);
}
const t0 = Date.now();
const tr = transcribe({ samples: audio, settings: { part: 'rhythm', instrument: 'guitar', tuning: 'std', channel: 'mix', start: 0, end: 0 }, title: 'chords', id: 'c' });
console.log(`time ${Date.now() - t0} ms, bpm ${tr.grid.bpm}, strums ${tr.strums?.length}`);
console.log('got:', tr.chords!.map(c => `${c.t.toFixed(2)} ${nm(c)} (${c.d.toFixed(2)}s c${c.conf})`).join(' | '));
// per-50ms frame agreement over the truth's span
let ok = 0, n = 0;
for (let t = truth[0].t + 0.05; t < end - 1; t += 0.05) {
  const a = truth.find(c => t >= c.t && t < c.t + c.d), b = tr.chords!.find(c => t >= c.t && t < c.t + c.d);
  if (!a) continue;
  n++; if (b && nm(a) === nm(b)) ok++;
}
console.log(`chord accuracy ${(100 * ok / n).toFixed(1)}%`);
import { buildChordLesson } from '../src/engine/chordlesson.ts';
const L = buildChordLesson(tr);
console.log('KEY', L.key.name, L.key.confidence, 'FORM', L.form, 'FEEL', L.feel);
console.log("VOCAB", L.vocab.map(u => `${u.name}=${u.numeral}(${u.role}) ${u.shape?.form} [${u.shape?.frets.map(f => f ?? "x").join("")}] d${u.difficulty}${u.easy ? " easy:" + u.easy.map(e => e.label).join("/") : ""}`).join(" | "));
console.log('LOOPS', JSON.stringify(L.loops));
console.log("STRUM", L.strum.map(s => s.slots.map(x => x || "·").join(" ") + `  (${s.bars} bars, ${s.name ?? "-"}) count: ${s.count.join(" ")}`).join("\n      "));
console.log('CAPO', JSON.stringify(L.capo));
console.log('CHANGES', L.changes.map(c => `${c.from}>${c.to} x${c.times} cost${c.cost} ${c.anchor ?? ''}`).join(' | '));
console.log('OVERVIEW\n - ' + L.overview.join('\n - '));
console.log('MNEMONICS\n - ' + L.mnemonics.map(m => m.label + ': ' + m.text).join('\n - '));
console.log('DRILLS\n - ' + L.drills.join('\n - '));
console.log('BARS', L.bars.map(b => b.slots.map(s => s.chord).join('/')).join(' | '));

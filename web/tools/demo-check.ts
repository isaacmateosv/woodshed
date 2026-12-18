// Prints ground truth vs transcription for the synthetic demo lick.
import { demoBacking, demoNotes } from '../src/engine/demo.ts';
import { renderNotes } from '../src/engine/synth.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import { buildLesson } from '../src/engine/lesson.ts';
import { writeFileSync } from 'node:fs';

const backing = process.argv.includes('--backing');
const truth = demoNotes();
const end = Math.max(...truth.map(n => n.t + n.d)) + 0.8;
const audio = renderNotes(truth, { sr: ANALYSIS_SR, from: 0, to: end, drive: 0.35 });
if (backing) { const b = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR); for (let i = 0; i < audio.length; i++) audio[i] += b[i] ?? 0; }
if (process.argv.includes('--wav')) writeFileSync(process.env.WAV_OUT ?? 'demo.f32', Buffer.from(audio.buffer));
const tr = transcribe({ samples: audio, settings: { instrument: 'guitar', tuning: 'std', channel: 'mix', start: 0, end: 0 }, title: 'demo', id: 'demo' });
const tag = (n: any) => [n.art, n.bend ? `b${n.bend}${n.release ? 'r' : ''}${n.prebend ? 'P' : ''}` : '', n.vib ? `~${n.vib.kind[0]}${n.vib.depth}` : '', n.dive ? `dive${n.dive}` : '', n.slideIn ? 'sin' : '', n.slideOut ? 'sout' : '', n.trem ? `trem${n.trem}` : ''].filter(Boolean).join(' ');
const used = new Set<number>();
for (const t of truth) {
  const j = tr.notes.findIndex((g, k) => !used.has(k) && Math.abs(g.t - t.t) <= 0.06 && g.p === t.p);
  if (j >= 0) used.add(j);
  const near = tr.notes.filter(g => Math.abs(g.t - t.t) < 0.12).map(g => `${g.p}@${g.t.toFixed(3)}(${tag(g)})`).join(' ');
  console.log(`${j >= 0 ? "OK  " : "MISS"} ${t.t.toFixed(3)} p${t.p} d${t.d.toFixed(2)} [${tag(t)}]  ${j >= 0 ? "-> " + tag(tr.notes[j]) + " d" + tr.notes[j].d.toFixed(2) : "  near: " + near}`);
}
console.log('--- extra (unmatched) ---');
tr.notes.forEach((g, k) => { if (!used.has(k)) console.log(`  ${g.t.toFixed(3)} p${g.p} d${g.d.toFixed(2)} [${tag(g)}] conf${g.conf.toFixed(2)}`); });
const L = buildLesson(tr);
console.log('key', L.key.tonic, L.key.quality, L.key.home.id, 'tech', L.techniques.map(t => `${t.id}:${t.count}`).join(' '));

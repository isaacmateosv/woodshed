// Usage: node tools/lesson.ts <transcription.json> [tuning] [bpm]
import { readFileSync } from 'node:fs';
import { buildLesson } from '../src/engine/lesson.ts';
import type { Transcription } from '../src/engine/types.ts';
import { tonicName } from '../src/engine/theory.ts';

const tr = JSON.parse(readFileSync(process.argv[2], 'utf8')) as Transcription;
if (process.argv[3]) tr.settings.tuning = process.argv[3];
const t0 = Date.now();
const L = buildLesson(tr, process.argv[4] ? { bpm: +process.argv[4] } : {});
console.log(`lesson in ${Date.now() - t0} ms; key ${tonicName(L.key.tonic, L.key.quality)} ${L.key.quality} conf ${L.key.confidence} home ${L.key.home.id} cov ${L.key.home.coverage}; phrases ${L.phrases.length}`);
console.log('OVERVIEW\n - ' + L.overview.join('\n - '));
for (const ph of L.phrases) {
  const ns = ph.noteIdx.map(i => tr.notes[i]);
  const tab = ns.map(n => `${n.art === 'tap' ? 't' : n.art === 'hammer' ? 'h' : n.art === 'pull' ? 'p' : n.art === 'slide' ? '/' : ''}${n.str}:${n.fret}${n.bend ? 'b' + n.bend : ''}${n.release ? 'r' : ''}${n.vib ? '~' : ''}${n.harm ? '*' : ''}`).join(' ');
  console.log(`\n#${ph.index + 1} ${ph.t0.toFixed(2)}-${ph.t1.toFixed(2)} "${ph.nickname}" — ${ph.name} [diff ${ph.difficulty}, ${ph.speed} n/s, conf ${ph.conf}]  scale ${ph.scale.id} ${Math.round(ph.scale.coverage*100)}%`);
  console.log('  tab: ' + tab);
  console.log('  names: ' + ph.names.join(' ') + '   degrees: ' + ph.degrees.join(' '));
  if (ph.motif) console.log('  motif: ' + JSON.stringify(ph.motif));
  console.log('  chunks: ' + ph.chunks.map(c => `${c.from}-${c.to}`).join(', ') + '  rhythm: ' + ph.rhythm.map(r => r.syllables).join(' | '));
  for (const s of ph.insight) console.log('  * ' + s);
  for (const m of ph.mnemonics) console.log(`  ~ ${m.label}: ${m.text}`);
  for (const d of ph.drills) console.log('  > ' + d);
}

// Usage: node tools/notes.ts <mono f32le 22050Hz> [out.json]
// Prints the transcription in a readable form for eyeballing against a reference.
import { readFileSync, writeFileSync } from 'node:fs';
import { transcribe } from '../src/engine/transcribe.ts';

const NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
const nm = (p: number) => NAMES[((p % 12) + 12) % 12] + (Math.floor(p / 12) - 1);

const buf = readFileSync(process.argv[2]);
const x = new Float32Array(buf.buffer, buf.byteOffset, buf.byteLength / 4).slice();
const t0 = Date.now();
const tr = transcribe({ samples: x, settings: { instrument: 'guitar', tuning: 'eb', channel: 'mix', start: 0, end: 0 }, title: 'clip', id: 'x' });
console.log(`time ${Date.now() - t0} ms  notes ${tr.notes.length}  tuning ${tr.tuningCents}c  bpm ${tr.grid.bpm} conf ${tr.grid.confidence} downbeat ${tr.grid.downbeat}`);
let line = '';
for (const n of tr.notes) {
  const tags = [n.art !== 'pick' ? n.art[0].toUpperCase() : '',
    n.bend ? `b${n.bend}${n.release ? 'r' : ''}${n.prebend ? 'pb' : ''}` : '',
    n.vib ? `~${n.vib.kind[0]}${n.vib.depth}` : '', n.slideIn ? '/in' : '', n.slideOut ? '\\out' : '', n.dive ? `dive${n.dive}` : '', n.trem ? `trem${n.trem}` : ''].filter(Boolean).join(',');
  line += `${n.t.toFixed(2)} ${nm(n.p)}(${n.p})${tags ? '[' + tags + ']' : ''} ${Math.round(n.d * 1000)}ms | `;
}
console.log(line.replace(/ \| /g, '\n'));
if (process.argv[3]) writeFileSync(process.argv[3], JSON.stringify(tr));

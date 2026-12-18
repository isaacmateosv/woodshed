// Usage: node tools/dump-track.ts <mono f32le 22050Hz> <out.json>
import { readFileSync, writeFileSync } from 'node:fs';
import { analyseFrames, defaultParams, trackLead, filterContours } from '../src/engine/pitch.ts';
import { biquad } from '../src/engine/dsp.ts';

const buf = readFileSync(process.argv[2]);
const x = new Float32Array(buf.buffer, buf.byteOffset, buf.byteLength / 4).slice();
let pk = 0; for (const v of x) pk = Math.max(pk, Math.abs(v));
for (let i = 0; i < x.length; i++) x[i] /= pk || 1;
biquad(x, 'highpass', 90, 22050);
const p = defaultParams('guitar');
let t0 = Date.now();
const fd = analyseFrames(x, p);
const t1 = Date.now();
const tr = trackLead(fd);
const t2 = Date.now();
filterContours(tr, 8, 0.25);
console.error(`frames=${fd.nFrames} K=${fd.K} analyse=${t1 - t0}ms viterbi=${t2 - t1}ms`);
const out = { hop: p.hop / p.sr, t0: p.win / 2 / p.sr, midi: Array.from(tr.midi, v => Number.isNaN(v) ? null : +v.toFixed(3)),
  strength: Array.from(tr.strength, v => +v.toFixed(3)), flux: Array.from(fd.flux, v => +v.toFixed(3)), energy: Array.from(tr.energy, v => +v.toFixed(1)) };
writeFileSync(process.argv[3], JSON.stringify(out));

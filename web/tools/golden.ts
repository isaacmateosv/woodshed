// Golden files for the Rust port's parity tests. Renders the three built-in example tracks,
// quantises them to 16-bit WAV (exactly what the Rust tests read back), and stores this engine's
// transcription and lesson of each, plus the lessons of the composed example transcriptions.
// Usage (from web/): node tools/golden.ts ../testdata [lessons]
// "lessons" keeps every stored transcription and only teaches them again. Use it after a change
// to the fingering or the lessons: the Rust engine hears the example bass better than this one,
// so its transcription of that track is the one on file.
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { exampleAudio, exampleTranscription } from '../src/app/examples.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import { buildLesson } from '../src/engine/lesson.ts';
import { buildChordLesson } from '../src/engine/chordlesson.ts';
import type { Part, Transcription } from '../src/engine/types.ts';

const dir = process.argv[2] ?? '../testdata';
mkdirSync(`${dir}/golden`, { recursive: true });

function wav16(q: Int16Array, sr: number): Buffer {
  const b = Buffer.alloc(44 + q.length * 2);
  b.write('RIFF', 0); b.writeUInt32LE(36 + q.length * 2, 4); b.write('WAVE', 8);
  b.write('fmt ', 12); b.writeUInt32LE(16, 16); b.writeUInt16LE(1, 20); b.writeUInt16LE(1, 22);
  b.writeUInt32LE(sr, 24); b.writeUInt32LE(sr * 2, 28); b.writeUInt16LE(2, 32); b.writeUInt16LE(16, 34);
  b.write('data', 36); b.writeUInt32LE(q.length * 2, 40);
  for (let i = 0; i < q.length; i++) b.writeInt16LE(q[i], 44 + i * 2);
  return b;
}
const lessonOf = (tr: Transcription) => (tr.settings.part === 'rhythm' ? buildChordLesson(structuredClone(tr)) : buildLesson(structuredClone(tr)));

const parts: Part[] = ['lead', 'rhythm', 'bass'];
if (process.argv[3] === 'lessons') {
  for (const name of parts.flatMap(p => [p, `${p}.example`])) {
    const tr: Transcription = JSON.parse(readFileSync(`${dir}/golden/${name}.transcription.json`, 'utf8'));
    const file = `${dir}/golden/${name}.lesson.json`;
    const lesson = JSON.parse(JSON.stringify(lessonOf(tr)));
    if (isDeepStrictEqual(lesson, JSON.parse(readFileSync(file, 'utf8')))) continue;
    // sorted keys, one value per line: the diff shows what the lesson says differently
    const sorted = (_: string, v: unknown) => (v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v);
    writeFileSync(file, JSON.stringify(lesson, sorted, 2));
    console.log(name, 'lesson changed');
  }
  process.exit();
}

for (const part of parts) {
  const audio = exampleAudio(part, ANALYSIS_SR);
  let pk = 0;
  for (const v of audio) pk = Math.max(pk, Math.abs(v));
  const g = pk > 0 ? 0.89 / pk : 1;
  const q = new Int16Array(audio.length);
  for (let i = 0; i < audio.length; i++) q[i] = Math.max(-32768, Math.min(32767, Math.round(audio[i] * g * 32767)));
  const x = new Float32Array(q.length);
  for (let i = 0; i < q.length; i++) x[i] = q[i] / 32768;
  writeFileSync(`${dir}/example-${part}.wav`, wav16(q, ANALYSIS_SR));
  const settings = { part, instrument: part === 'bass' ? 'bass' : 'guitar', tuning: part === 'bass' ? 'bass' : 'std', channel: 'mix', start: 0, end: 0 } as const;
  const tr = transcribe({ samples: x, settings, title: `example-${part}`, id: `golden-${part}` });
  tr.created = 0;
  writeFileSync(`${dir}/golden/${part}.transcription.json`, JSON.stringify(tr));
  writeFileSync(`${dir}/golden/${part}.lesson.json`, JSON.stringify(lessonOf(tr)));
  const ex = exampleTranscription(part);
  writeFileSync(`${dir}/golden/${part}.example.transcription.json`, JSON.stringify(ex));
  writeFileSync(`${dir}/golden/${part}.example.lesson.json`, JSON.stringify(lessonOf(ex)));
  console.log(part, `${(x.length / ANALYSIS_SR).toFixed(1)} s`, `${tr.notes.length} notes`, `${tr.chords?.length} chords`, `bpm ${tr.grid.bpm}`);
}

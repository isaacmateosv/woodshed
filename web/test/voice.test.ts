import { test } from 'node:test';
import assert from 'node:assert/strict';
import { exampleTranscription } from '../src/app/examples.ts';
import { renderNotes } from '../src/engine/synth.ts';
import { renderStrums } from '../src/engine/strumsynth.ts';
import { voiceNotes, voiceStrums } from '../src/engine/voice.ts';
import { tuningById } from '../src/engine/fretboard.ts';

const peak = (x: Float32Array) => x.reduce((m, v) => Math.max(m, Math.abs(v)), 0);
const finite = (x: Float32Array) => x.every(Number.isFinite);

test('playback voices keep the synth timeline, stay finite and do not clip', () => {
  const sr = 32000;
  for (const part of ['lead', 'bass'] as const) {
    const tr = exampleTranscription(part);
    const o = { sr, from: 0.5, to: 3, speed: 0.75, countIn: 0.6, clicks: [0, 0.6, 1.2], instrument: part === 'bass' ? 'bass' as const : 'guitar' as const };
    const v = voiceNotes(tr.notes, o), p = renderNotes(tr.notes, o);
    assert.equal(v.length, p.length, part);
    assert.ok(finite(v), part);
    assert.ok(peak(v) > 0.3 && peak(v) <= 0.6 + 0.36, `${part} peak ${peak(v)}`);
  }
  const tr = exampleTranscription('rhythm');
  const strums = (tr.strums ?? []).map(s => ({ t: s.t, dir: 'D' as const, acc: s.a }));
  const o = { sr, from: 0, to: 4 };
  const v = voiceStrums(tr.chords!, strums, tuningById('std'), o);
  assert.equal(v.length, renderStrums(tr.chords!, strums, tuningById('std'), o).length);
  assert.ok(finite(v) && peak(v) <= 0.6001);
});

test('the new synth options default to the old output', () => {
  const tr = exampleTranscription('lead');
  const a = renderNotes(tr.notes, { sr: 22050, from: 0, to: 2 });
  const b = renderNotes(tr.notes, { sr: 22050, from: 0, to: 2, pickPos: 0.13, scrape: 0.3, detune: 0, tone: true });
  assert.deepEqual(a, b);
});

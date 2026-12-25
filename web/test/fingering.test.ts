import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { chordShape } from '../src/engine/chordshapes.ts';
import { checkHeldGrip } from '../src/engine/chords.ts';
import { assignFingering, TUNINGS } from '../src/engine/fretboard.ts';
import { buildLesson } from '../src/engine/lesson.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import type { Chord, Note, Transcription } from '../src/engine/types.ts';

test('the recorded lead stays in position, slides on one finger and stops with the written part', () => {
  const wav = readFileSync(new URL('../../testdata/example-lead.wav', import.meta.url));
  // This fixture is mono PCM16 with a 44-byte header.
  assert.equal(wav.readUInt32LE(24), ANALYSIS_SR);
  assert.equal(wav.toString('ascii', 36, 40), 'data');
  const pcm = new Int16Array(wav.buffer, wav.byteOffset + 44, (wav.length - 44) / 2);
  const reference: Transcription = JSON.parse(readFileSync(new URL('../../testdata/golden/lead.example.transcription.json', import.meta.url), 'utf8'));
  const tr = transcribe({ samples: Float32Array.from(pcm, v => v / 32768), settings: reference.settings, title: 'Lead', id: 'test' });
  buildLesson(tr);
  assert.equal(tr.notes.length, reference.notes.length);
  let matches = 0;
  tr.notes.forEach((n, i) => {
    const expected = reference.notes[i];
    assert.equal(n.p, expected.p);
    assert.ok(Math.abs(n.t - expected.t) < 0.025);
    if (n.str === expected.str && n.fret === expected.fret) matches++;
    if (expected.art === 'tap') {
      assert.equal(n.art, 'tap');
      assert.equal(n.finger, undefined);
    } else if (n.fret) {
      assert.ok(n.finger && n.finger <= 4 && n.hand);
    }
    if (expected.art === 'slide') {
      const prev = tr.notes[i - 1];
      assert.equal(n.art, 'slide');
      assert.equal(n.str, prev.str);
      assert.equal(n.finger, prev.finger);
      assert.equal(n.hand! - prev.hand!, n.fret! - prev.fret!);
    }
  });
  assert.ok(matches >= 39);
  assert.doesNotMatch(JSON.stringify(tr.notes), /"(finger|hand)":/);
});

test('every fretted chord string has a finger that stays at one fret', () => {
  for (const tuning of TUNINGS.filter(t => !t.id.startsWith('bass'))) {
    for (let root = 0; root < 12; root++) {
      for (const quality of ['maj', 'min', '5', '7', 'm7', 'maj7', 'sus4', 'sus2', 'dim'] as const) {
        const shape = chordShape(root, quality, tuning)!;
        assert.equal(shape.frets.length, tuning.strings.length);
        const held = new Map<number, number>();
        shape.frets.forEach((fret, i) => {
          if (!fret) return;
          const finger = shape.fingers[i];
          assert.ok(finger && finger >= 1 && finger <= 4);
          assert.equal(held.get(finger) ?? fret, fret);
          held.set(finger, fret);
        });
      }
    }
  }
});

test('a supported whole-step bend moves with the tuning', () => {
  for (const [id, fret] of [['std', 3], ['eb', 4], ['7std', 3]] as const) {
    const n: Note = { id: 'bend', t: 0, d: 1.2, p: 58, vel: 0.8, conf: 1, art: 'pick', bend: 2 };
    const tuning = TUNINGS.find(t => t.id === id)!;
    assignFingering([n], tuning);
    assert.deepEqual([n.str, n.fret, n.finger], [tuning.strings.length - 3, fret, 3]);
  }
});

test('a doubtful tie does not move the hand, and a bass line stays in the first frets', () => {
  const line = (ps: number[], step: number, art: (i: number) => Note['art']): Note[] =>
    ps.map((p, i) => ({ id: `n${i}`, t: i * step, d: step * 0.95, p, vel: 0.8, conf: 1, art: art(i) }));
  const box = line([57, 60, 62, 64, 67, 69, 67, 64, 62, 60, 57], 0.15, i => (!i ? 'pick' : i < 6 ? 'hammer' : 'pull'));
  assignFingering(box, TUNINGS.find(t => t.id === 'std')!);
  assert.ok(box.every(n => n.hand && n.hand === box[0].hand));
  const bass = line([36, 36, 36, 36, 43, 43, 41, 40], 0.25, () => 'pick');
  assignFingering(bass, TUNINGS.find(t => t.id === 'bass')!);
  assert.deepEqual([bass[0].str, bass[0].fret], [1, 3]);
  assert.ok(bass.every(n => n.fret! <= 5));
});

test('a sustained third resolves an uncertain power chord while edits survive', () => {
  const tuning = TUNINGS.find(t => t.id === 'std')!;
  for (const [third, locked, expected] of [[0, false, '5'], [369.99, false, 'maj'], [349.23, false, 'min'], [369.99, true, '5']] as const) {
    const x = Float32Array.from({ length: ANALYSIS_SR * 2 }, (_, i) => {
      const phase = i * 2 * Math.PI / ANALYSIS_SR;
      return Math.sin(phase * 146.83) + Math.sin(phase * 220) + Math.sin(phase * third);
    });
    const chord: Chord = { t: 0, d: 2, root: 2, q: '5', conf: 0.5, locked };
    checkHeldGrip(x, ANALYSIS_SR, [chord], tuning);
    assert.equal(chord.q, expected);
  }
});

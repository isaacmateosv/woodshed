// Engine tests: synthetic ground truth through the full pipeline, plus unit checks.
// Run: node --test test/
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { demoBacking, demoNotes } from '../src/engine/demo.ts';
import { renderNotes } from '../src/engine/synth.ts';
import { ANALYSIS_SR, transcribe } from '../src/engine/transcribe.ts';
import { buildLesson } from '../src/engine/lesson.ts';
import { spell, findKey } from '../src/engine/theory.ts';
import { RealFFT } from '../src/engine/dsp.ts';
import type { Note } from '../src/engine/types.ts';

function score(truth: Note[], got: Note[], tol = 0.06) {
  const used = new Set<number>();
  const pairs: [Note, Note][] = [];
  for (const t of truth) {
    const j = got.findIndex((g, k) => !used.has(k) && Math.abs(g.t - t.t) <= tol && g.p === t.p);
    if (j >= 0) { used.add(j); pairs.push([t, got[j]]); }
  }
  const hit = pairs.length;
  const p = got.length ? hit / got.length : 0, r = truth.length ? hit / truth.length : 0;
  // technique agreement on the matched notes
  const same = (pred: (n: Note) => boolean) => pairs.filter(([t, g]) => pred(t) === pred(g)).length / Math.max(1, hit);
  const tech = {
    articulation: pairs.filter(([t, g]) => t.art === g.art).length / Math.max(1, hit),
    bend: same(n => !!n.bend), release: same(n => !!n.release), prebend: same(n => !!n.prebend),
    vibrato: same(n => !!n.vib), dive: same(n => !!n.dive),
  };
  return { precision: p, recall: r, f1: p + r ? (2 * p * r) / (p + r) : 0, hit, tech };
}

function run(withBacking: boolean) {
  const truth = demoNotes();
  const end = Math.max(...truth.map(n => n.t + n.d)) + 0.8;
  const audio = renderNotes(truth, { sr: ANALYSIS_SR, from: 0, to: end, drive: 0.35 });
  if (withBacking) {
    const back = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR);
    for (let i = 0; i < audio.length; i++) audio[i] += back[i] ?? 0;
  }
  const tr = transcribe({ samples: audio, settings: { instrument: 'guitar', tuning: 'std', channel: 'mix', start: 0, end: 0 }, title: 'demo', id: 'demo' });
  return { truth, tr };
}

test('real FFT matches a pure tone', () => {
  const n = 1024, fft = new RealFFT(n), x = new Float64Array(n), mag = new Float64Array(n / 2 + 1);
  for (let i = 0; i < n; i++) x[i] = Math.sin((2 * Math.PI * 37 * i) / n);
  fft.magnitude(x, mag);
  let best = 0;
  for (let k = 1; k <= n / 2; k++) if (mag[k] > mag[best]) best = k;
  assert.equal(best, 37);
  assert.ok(Math.abs(mag[37] - n / 2) < 1e-6);
});

test('spelling follows the key', () => {
  assert.equal(spell(66, 3, 'minor'), 'G♭');   // ♭3 of E♭ minor
  assert.equal(spell(71, 3, 'minor'), 'C♭');   // ♭6 of E♭ minor
  assert.equal(spell(66, 4, 'minor'), 'F♯');   // 2 of E minor
  assert.equal(spell(69, 3, 'minor'), 'A');    // ♭5 of E♭ minor, no double flat
});

for (const backing of [false, true]) {
  test(`synthetic lick ${backing ? 'with backing' : 'clean'}: notes, key, techniques`, () => {
    const { truth, tr } = run(backing);
    const s = score(truth, tr.notes);
    console.log(`  ${backing ? 'backing' : 'clean'}: F1=${s.f1.toFixed(2)} P=${s.precision.toFixed(2)} R=${s.recall.toFixed(2)} (${s.hit}/${truth.length}, got ${tr.notes.length}) bpm=${tr.grid.bpm}`);
    console.log('  techniques agree: ' + Object.entries(s.tech).map(([k, v]) => `${k} ${Math.round(v * 100)}%`).join(', '));
    assert.ok(s.f1 >= (backing ? 0.9 : 0.95), `note F1 too low: ${s.f1}`);
    assert.ok(s.tech.articulation >= 0.85, `articulation agreement ${s.tech.articulation}`);
    for (const k of ['bend', 'release', 'prebend', 'vibrato', 'dive'] as const) assert.ok(s.tech[k] >= 0.9, `${k} agreement ${s.tech[k]}`);
    const L = buildLesson(tr);
    assert.equal(L.key.tonic, 9, 'tonic should be A');
    assert.equal(L.key.quality, 'minor');
    const tech = new Set(L.techniques.map(t => t.id));
    for (const id of ['bend', 'vibrato', 'tap']) assert.ok(tech.has(id), `missing technique ${id}`);
    assert.ok(Math.abs(tr.grid.bpm - 100) < 4 || Math.abs(tr.grid.bpm - 200) < 6 || Math.abs(tr.grid.bpm - 50) < 3, `tempo ${tr.grid.bpm}`);
  });
}

test('key finding on a plain A minor pentatonic line', () => {
  const ns: Note[] = [57, 60, 62, 64, 67, 69, 67, 64, 62, 60, 57].map((p, i) => ({ id: 'k' + i, t: i * 0.3, d: 0.28, p, vel: 1, conf: 1, art: 'pick' }));
  const k = findKey(ns, new Set([10]));
  assert.equal(k.tonic, 9);
  assert.equal(k.home.id, 'minpent');
});

test('rhythm part: chords, bar lines, key and strum pattern of a strummed loop with a band', async () => {
  const { demoChords, demoStrums, demoChordBass } = await import('../src/engine/demo.ts');
  const { renderStrums } = await import('../src/engine/strumsynth.ts');
  const { tuningById } = await import('../src/engine/fretboard.ts');
  const { buildChordLesson } = await import('../src/engine/chordlesson.ts');
  const truth = demoChords();
  const end = truth[truth.length - 1].t + truth[truth.length - 1].d + 1;
  const audio = renderStrums(truth, demoStrums(truth), tuningById('std'), { sr: ANALYSIS_SR, from: 0, to: end });
  const bass = demoChordBass(ANALYSIS_SR, audio.length / ANALYSIS_SR, truth);
  const drums = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR);
  for (let i = 0; i < audio.length; i++) audio[i] += (bass[i] ?? 0) + 0.6 * (drums[i] ?? 0);
  const tr = transcribe({ samples: audio, settings: { part: 'rhythm', instrument: 'guitar', tuning: 'std', channel: 'mix', start: 0, end: 0 }, title: 'loop', id: 'r' });
  // chords, frame by frame
  const nm = (c: { root: number; q: string }) => (c.q === 'N' ? 'N' : `${c.root}:${c.q}`);
  let ok = 0, n = 0;
  for (let t = truth[0].t + 0.05; t < end - 1; t += 0.05) {
    const a = truth.find(c => t >= c.t && t < c.t + c.d), b = tr.chords!.find(c => t >= c.t && t < c.t + c.d);
    if (!a) continue;
    n++;
    if (b && nm(a) === nm(b)) ok++;
  }
  assert.ok(ok / n >= 0.95, `chord accuracy ${(ok / n).toFixed(3)}`);
  const L = buildChordLesson(tr);
  assert.equal(L.key.name, 'A minor');
  assert.deepEqual(L.bars.slice(0, 8).map(b => b.slots.map(s => s.chord).join('/')), ['Am', 'F', 'C', 'G', 'Am', 'F', 'C', 'G']);
  assert.deepEqual(L.loops[0]?.chords, ['Am', 'F', 'C', 'G']);
  assert.equal(L.loops[0]?.nickname, 'The axis loop');
  assert.equal(L.strum[0]?.slots.map(x => x || '.').join(''), 'D.DU.UDU');
  assert.ok(L.vocab.find(u => u.name === 'F')?.easy?.length, 'F gets a smaller stand-in shape');
});

test('bass part: a root–fifth–octave line under a strummed band', async () => {
  const { demoChords, demoStrums, demoBassLine } = await import('../src/engine/demo.ts');
  const { renderStrums } = await import('../src/engine/strumsynth.ts');
  const { tuningById } = await import('../src/engine/fretboard.ts');
  const chords = demoChords();
  const line = demoBassLine(chords);
  const end = chords[chords.length - 1].t + chords[chords.length - 1].d + 1;
  const audio = renderNotes(line, { sr: ANALYSIS_SR, from: 0, to: end, sustainDb: 20, drive: 0, instrument: 'bass' });
  const gtr = renderStrums(chords, demoStrums(chords), tuningById('std'), { sr: ANALYSIS_SR, from: 0, to: end });
  const drums = demoBacking(ANALYSIS_SR, audio.length / ANALYSIS_SR);
  for (let i = 0; i < audio.length; i++) audio[i] += 0.5 * (gtr[i] ?? 0) + 0.3 * (drums[i] ?? 0);
  const tr = transcribe({ samples: audio, settings: { part: 'bass', instrument: 'bass', tuning: 'bass', channel: 'mix', start: 0, end: 0 }, title: 'bass', id: 'b' });
  const s = score(line, tr.notes);
  assert.ok(s.f1 >= 0.88, `bass F1 ${s.f1.toFixed(2)}`);
  const L = buildLesson(tr);
  assert.equal(L.key.tonic, 9);
  assert.equal(L.key.quality, 'minor');
  assert.equal(L.groove?.archetype, 'r58');
  assert.ok((L.groove?.rootOnChange ?? 0) >= 0.85, `root on change ${L.groove?.rootOnChange}`);
  assert.ok((L.groove?.approaches ?? 0) >= 3, 'approach notes found');
  assert.ok(L.phrases[0].roles?.length, 'phrases carry chord roles');
});

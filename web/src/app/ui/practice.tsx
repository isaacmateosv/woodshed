// Practice (spaced repetition with a tempo ladder), the analysis settings in Fix, and Export.

import { useEffect, useState } from 'preact/hooks';
import type { Lesson, Overrides, Part, Transcription } from '../../engine/types.ts';
import type { ChordLesson } from '../../engine/chordlesson.ts';
import { TUNINGS } from '../../engine/fretboard.ts';
import { FLAT_NAMES, SCALES, SHARP_NAMES, tonicName } from '../../engine/theory.ts';
import { asciiTab, chartText, midiFile, safeName } from '../exports.ts';
import { capability, copyText, zipFiles, type Downloads } from '../platform.ts';
import { newCard, rate, today, type Card, type Progress, type SongDoc } from '../store.ts';
import type { Region } from './rhythm.tsx';

export type LoopTarget = { kind: 'phrase'; i: number } | { kind: 'bars'; a: number; b: number } | { kind: 'region'; r: Region };
interface Item { id: string; title: string; sub: string; target: LoopTarget }

function items(part: Part, L: Lesson | null, CL: ChordLesson | null): Item[] {
  if (part !== 'rhythm' && L) {
    return L.phrases.map((ph, i) => ({ id: 'ph:' + ph.id, title: `${i + 1}. ${ph.nickname}`, sub: `${ph.name} · difficulty ${ph.difficulty}/5`, target: { kind: 'phrase', i } }));
  }
  if (!CL) return [];
  const out: Item[] = [];
  const seen = new Set<string>();
  CL.lines.forEach((ln, k) => {
    if (ln.repeatOf !== undefined || seen.has(ln.label)) return;
    seen.add(ln.label);
    const names = ln.bars.map(b => CL.bars[b].slots.map(s => s.chord).join(' ')).join(' | ');
    out.push({ id: `ln:${ln.label}`, title: `Line ${ln.label}`, sub: names, target: { kind: 'bars', a: ln.bars[0], b: ln.bars[ln.bars.length - 1] } });
    void k;
  });
  if (CL.strum[0] && CL.lines[0]) out.push({ id: 'st:0', title: 'Strum pattern', sub: CL.strum[0].slots.map(s => s || '·').join(' '), target: { kind: 'bars', a: CL.lines[0].bars[0], b: CL.lines[0].bars[Math.min(1, CL.lines[0].bars.length - 1)] } });
  return out;
}

const dayLabel = (d: number) => (d <= 0 ? 'today' : d === 1 ? 'tomorrow' : `in ${d} days`);

export function PracticeView({ part, L, CL, progress, onRate, onLoop, extra }: {
  part: Part; L: Lesson | null; CL: ChordLesson | null; progress: Progress;
  onRate: (id: string, q: 1 | 2 | 3 | 4) => void; onLoop: (t: LoopTarget, speed: number) => void;
  extra?: { id: string; title: string; sub: string; target: LoopTarget }[];
}) {
  const list = [...items(part, L, CL), ...(extra ?? [])];
  const t = today();
  const due = list.filter(x => !progress.cards[x.id] || progress.cards[x.id].due <= t);
  const later = list.filter(x => progress.cards[x.id] && progress.cards[x.id].due > t).sort((a, b) => progress.cards[a.id].due - progress.cards[b.id].due);
  let streak = 0;
  for (let d = (progress.log[t] ?? 0) > 0 ? t : t - 1; (progress.log[d] ?? 0) > 0; d--) streak++;
  const mins = progress.log[t] ?? 0;
  const week = Array.from({ length: 7 }, (_, k) => progress.log[t - 6 + k] ?? 0);
  const top = Math.max(10, ...week);
  const row = (x: Item) => {
    const c: Card | undefined = progress.cards[x.id];
    const spd = c?.spd ?? 0.7;
    const preview = (q: 1 | 2 | 3 | 4) => dayLabel(rate(c ?? newCard(), q).ivl);
    return (
      <li class="pr-item" key={x.id}>
        <div class="pr-main">
          <div class="pr-title">{x.title}</div>
          <div class="sub">{x.sub}</div>
          <div class="fine">{!c ? 'New' : c.due <= t ? 'Due now' : `Next ${dayLabel(c.due - t)}`} · practice at <b>{Math.round(spd * 100)}%</b> speed{c?.reps ? ` · ${c.reps} clean run${c.reps === 1 ? '' : 's'}` : ''}</div>
        </div>
        <div class="pr-actions">
          <button type="button" class="primary small" onClick={() => onLoop(x.target, spd)}>Loop at {Math.round(spd * 100)}%</button>
          <div class="rates" role="group" aria-label={`How did ${x.title} go?`}>
            <button type="button" class="rate r1" onClick={() => onRate(x.id, 1)} title={`Again: back ${preview(1)}, 5% slower`}>Again</button>
            <button type="button" class="rate r2" onClick={() => onRate(x.id, 2)} title={`Hard: back ${preview(2)}`}>Hard</button>
            <button type="button" class="rate r3" onClick={() => onRate(x.id, 3)} title={`Good: back ${preview(3)}, 5% faster`}>Good</button>
            <button type="button" class="rate r4" onClick={() => onRate(x.id, 4)} title={`Easy: back ${preview(4)}, 10% faster`}>Easy</button>
          </div>
        </div>
      </li>
    );
  };
  return (
    <>
      <section class="card pr-stats">
        <div class="stat"><span class="num">{due.length}</span><span class="sub">to practise today</span></div>
        <div class="stat"><span class="num">{Math.round(mins)}</span><span class="sub">minutes today</span></div>
        <div class="stat"><span class="num">{streak}</span><span class="sub">day streak</span></div>
        <div class="week" aria-label="Minutes practised over the last seven days">
          {week.map((m, k) => <span key={k} class="wk" style={{ height: `${Math.max(4, (m / top) * 44)}px` }} title={`${Math.round(m)} min`} />)}
        </div>
      </section>
      <section class="card">
        <h2>How to practise</h2>
        <p>Loop each item slowly until it is clean three times in a row, then rate it. <b>Good</b> raises its speed 5% and brings it back in a few days; <b>Again</b> slows it down and brings it back today. Short daily sessions beat long weekly ones.</p>
        {due.length ? <ul class="pr-list">{due.map(row)}</ul> : <p class="ok">All caught up for today. Play the whole track along with the recording, or pick anything below to keep it fresh.</p>}
      </section>
      {later.length > 0 && (
        <section class="card">
          <h2>Coming back later</h2>
          <ul class="pr-list">{later.map(row)}</ul>
        </section>
      )}
    </>
  );
}

// ------------------------------------------------------------------ Fix: analysis settings

export function FixSettings({ part, ov, setOv, tuning, setTuning, detected, bpm, canUndo, undo }: {
  part: Part; ov: Overrides; setOv: (o: Overrides) => void; tuning: string; setTuning: (id: string) => void;
  detected: { tonic: number; quality: 'major' | 'minor'; flats: boolean }; bpm: number; canUndo: boolean; undo: () => void;
}) {
  const names = detected.flats ? FLAT_NAMES : SHARP_NAMES;
  const [bpmText, setBpmText] = useState(String(Math.round(bpm * 10) / 10));
  useEffect(() => setBpmText(String(Math.round(bpm * 10) / 10)), [bpm]);
  const tunings = TUNINGS.filter(t => (part === 'bass' ? t.id.startsWith('bass') : !t.id.startsWith('bass')));
  const shift = ov.downbeatShift ?? 0;
  const commitBpm = (v: number) => { if (Number.isFinite(v) && v >= 30 && v <= 320) setOv({ ...ov, bpm: v }); };
  return (
    <section class="card">
      <div class="fix-head">
        <h2>Analysis settings</h2>
        <button type="button" class="secondary" disabled={!canUndo} onClick={undo}>Undo last change</button>
      </div>
      <div class="form-grid">
        <label for="fx-tonic">Key centre</label>
        <select id="fx-tonic" value={ov.tonic === undefined ? '' : String(ov.tonic)} onChange={e => {
          const v = (e.currentTarget as HTMLSelectElement).value;
          const o = { ...ov };
          if (v === '') delete o.tonic; else o.tonic = Number(v);
          setOv(o);
        }}>
          <option value="">Detected ({tonicName(detected.tonic, detected.quality)} {detected.quality})</option>
          {names.map((n, i) => <option key={i} value={String(i)}>{n}</option>)}
        </select>
        <label for="fx-mode">Scale</label>
        <select id="fx-mode" value={ov.mode ?? ''} onChange={e => {
          const v = (e.currentTarget as HTMLSelectElement).value;
          const o = { ...ov };
          if (v === '') delete o.mode; else o.mode = v;
          setOv(o);
        }}>
          <option value="">Detected</option>
          {SCALES.map(s => <option key={s.id} value={s.id}>{s.name}</option>)}
        </select>
        <label for="fx-bpm">Tempo (BPM)</label>
        <div class="inline">
          <input id="fx-bpm" type="number" inputMode="decimal" min="30" max="320" step="0.5" value={bpmText}
            onInput={e => setBpmText((e.currentTarget as HTMLInputElement).value)}
            onChange={e => commitBpm(Number((e.currentTarget as HTMLInputElement).value))} />
          <button type="button" class="secondary" onClick={() => commitBpm(Math.round(bpm / 2 * 10) / 10)}>Half</button>
          <button type="button" class="secondary" onClick={() => commitBpm(Math.round(bpm * 2 * 10) / 10)}>Double</button>
          {ov.bpm !== undefined && <button type="button" class="ghost" onClick={() => { const o = { ...ov }; delete o.bpm; setOv(o); }}>Detected</button>}
        </div>
        <span class="lab-text" id="fx-bar-l">First beat of the bar</span>
        <div class="inline" role="group" aria-labelledby="fx-bar-l">
          <button type="button" class="secondary" onClick={() => setOv({ ...ov, downbeatShift: shift <= -3 ? 0 : shift - 1 })}>One beat earlier</button>
          <button type="button" class="secondary" onClick={() => setOv({ ...ov, downbeatShift: shift >= 3 ? 0 : shift + 1 })}>One beat later</button>
          {shift !== 0 && <span class="fine">moved {Math.abs(shift)} beat{Math.abs(shift) === 1 ? '' : 's'} {shift < 0 ? 'earlier' : 'later'}</span>}
        </div>
        <label for="fx-tuning">Tuning</label>
        <select id="fx-tuning" value={tuning} onChange={e => setTuning((e.currentTarget as HTMLSelectElement).value)}>
          {tunings.map(t => <option key={t.id} value={t.id}>{t.name}</option>)}
        </select>
      </div>
      <p class="fine">If the count feels off, set the tempo first, then move the bar line until beat 1 lands where the music says “one”.</p>
    </section>
  );
}

// ------------------------------------------------------------------ Export

export function ExportView({ part, tr, L, CL, doc }: { part: Part; tr: Transcription; L: Lesson | null; CL: ChordLesson | null; doc: SongDoc }) {
  const [dl, setDl] = useState<Downloads | null>(null);
  const [msg, setMsg] = useState('');
  useEffect(() => { let live = true; capability<Downloads>('downloads').then(d => { if (live) setDl(d); }); return () => { live = false; }; }, []);
  const title = doc.title;
  const text = part !== 'rhythm' && L ? asciiTab(tr.notes, L.tuning, L.grid, title) : CL ? chartText(CL, false, title) : '';
  const base = safeName(title) + (part === 'rhythm' ? '-chords' : part === 'bass' ? '-bass' : '-lead');
  const json = () => JSON.stringify({ ...doc, tr: { ...doc.tr, contour: undefined } });
  const save = async (filename: string, data: string | Uint8Array) => {
    if (!dl) return;
    try {
      await dl.save({ filename, data });
      setMsg(`Saved ${filename}.`);
    } catch (e) {
      const code = (e as { code?: string })?.code;
      if (code === 'declined') setMsg('Download cancelled.');
      else if (code === 'rate_limited') setMsg('Another download is waiting for your answer.');
      else { setMsg('Downloads are not available here. Use Copy instead.'); if (code === 'unavailable' || code === 'not_granted') setDl(null); }
    }
  };
  return (
    <section class="card">
      <h2>{part === 'rhythm' ? 'Chord chart' : 'Tab'} to print or share</h2>
      <pre class="ascii" tabIndex={0} aria-label={part === 'rhythm' ? 'Chord chart as text' : 'Tab as text'}>{text}</pre>
      <div class="btn-row">
        <button type="button" class="primary" onClick={async () => setMsg((await copyText(text)) ? 'Copied to the clipboard.' : 'The browser refused the copy. Select the text above and copy it.')}>Copy {part === 'rhythm' ? 'chart' : 'tab'}</button>
        {dl && <button type="button" class="secondary" onClick={() => save(base + '.txt', text)}>Download .txt</button>}
        {dl && <button type="button" class="secondary" onClick={() => save(base + '.json', json())}>Download analysis (.json)</button>}
        {dl && <button type="button" class="secondary" onClick={() => save(base + '.zip', zipFiles([
          { name: base + '.txt', data: text },
          { name: base + '.mid', data: L ? midiFile(tr, L.tuning) : midiFile(tr, CL!.tuning) },
          { name: base + '.json', data: json() },
        ]))}>Download all (.zip with MIDI)</button>}
      </div>
      {msg && <p class="fine" role="status">{msg}</p>}
      <p class="fine">The .json file keeps the analysis, your corrections and your practice history; import it from the Library on another device. The MIDI file opens in any notation app or DAW.</p>
    </section>
  );
}

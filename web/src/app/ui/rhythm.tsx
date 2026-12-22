// Rhythm part: the chart bar by bar, the chord under the playhead, the strum pattern, the loop's
// story, every chord as a shape (with easier stand-ins), capo idea, change drills, and the
// chord editor used in the Fix tab.

import { useState } from 'preact/hooks';
import type { Chord, ChordQuality, Transcription } from '../../engine/types.ts';
import type { ChordLesson, ChordUse } from '../../engine/chordlesson.ts';
import { chordAtTime } from '../../engine/chords.ts';
import { beatPosition } from '../../engine/rhythm.ts';
import { FLAT_NAMES, SHARP_NAMES } from '../../engine/theory.ts';
import { AskClaude, Bullets, Mnemonics, Seg, pct, usePos } from './common.tsx';
import { ChordBox, StrumGrid } from './svg.tsx';

export type Region = { from: number; to: number; label: string };

const keyOf = (c: { root: number; q: ChordQuality }) => `${c.root}:${c.q}`;

function vocabAt(CL: ChordLesson, tr: Transcription, t: number): { now?: ChordUse; next?: ChordUse } {
  const chords = tr.chords ?? [];
  const c = chordAtTime(chords, t);
  if (!c) return {};
  const now = CL.vocab.find(v => v.key === keyOf(c));
  const i = chords.indexOf(c);
  let next: ChordUse | undefined;
  for (let k = i + 1; k < chords.length; k++) {
    if (chords[k].q === 'N' || keyOf(chords[k]) === keyOf(c)) continue;
    next = CL.vocab.find(v => v.key === keyOf(chords[k]));
    break;
  }
  return { now, next };
}

export function NowChord({ CL, tr, idle }: { CL: ChordLesson; tr: Transcription; idle: number }) {
  const pos = usePos();
  const { now, next } = vocabAt(CL, tr, pos ?? idle);
  if (!now) return <div class="now empty"><p class="fine">No chord here.</p></div>;
  return (
    <div class="now" aria-live="off">
      <div class="now-main">
        {now.shape && <ChordBox shape={now.shape} label={`${now.name} chord shape`} />}
        <div>
          <div class="kicker">{pos === null ? 'Chord' : 'Now'}</div>
          <div class="now-name">{now.name}</div>
          <div class="sub">{now.numeral} · {now.role}</div>
        </div>
      </div>
      {next && (
        <div class="now-next">
          <div class="kicker">Next</div>
          {next.shape && <ChordBox shape={next.shape} label={`${next.name} chord shape`} />}
          <div class="now-name small">{next.name}</div>
        </div>
      )}
    </div>
  );
}

export function Chart({ CL, sel, onSel, numerals, edit }: {
  CL: ChordLesson; sel: [number, number] | null; onSel: (a: number, b: number) => void; numerals: boolean;
  edit?: (bar: number, slot: number) => void;
}) {
  const pos = usePos();
  const cur = pos === null ? -1 : CL.bars.findIndex(b => pos >= b.t0 && pos < b.t1);
  const bpb = CL.grid.beatsPerBar || 4;
  if (!CL.bars.length) return <p class="fine">No bars to show yet.</p>;
  return (
    <div class="chart" role="list" aria-label="Chord chart">
      {CL.lines.map((ln, k) => (
        <div class="cline" key={k} role="listitem">
          <button type="button" class="cl-label" onClick={() => onSel(ln.bars[0], ln.bars[ln.bars.length - 1])} title="Loop this line">{ln.label}</button>
          <div class="cbars">
            {ln.bars.map(bi => {
              const b = CL.bars[bi];
              const inSel = sel && bi >= sel[0] && bi <= sel[1];
              return (
                <div key={bi} class={`cbar${bi === cur ? ' on' : ''}${inSel ? ' sel' : ''}`}>
                  {b.slots.map((s, si) => {
                    const end = b.slots[si + 1]?.beat ?? bpb;
                    return (
                      <button type="button" key={si} class="cslot" style={{ flexGrow: end - s.beat }}
                        onClick={e => (edit ? edit(bi, si) : onSel(e.shiftKey && sel ? Math.min(sel[0], bi) : bi, e.shiftKey && sel ? Math.max(sel[1], bi) : bi))}
                        aria-label={`Bar ${bi + 1}${b.slots.length > 1 ? `, beat ${s.beat + 1}` : ''}: ${s.chord || 'no chord'}`}>
                        {(numerals ? s.numeral : s.chord) || '—'}
                      </button>
                    );
                  })}
                </div>
              );
            })}
          </div>
        </div>
      ))}
    </div>
  );
}

function LiveStrum({ CL, k }: { CL: ChordLesson; k: number }) {
  const pos = usePos();
  const pat = CL.strum[k];
  let active: number | null = null;
  if (pos !== null && pat) {
    const bpb = CL.grid.beatsPerBar || 4;
    const rel = beatPosition(pos, CL.grid.beats) - CL.grid.downbeat;
    const inBar = ((rel % bpb) + bpb) % bpb;
    active = Math.min(pat.slots.length - 1, Math.floor(inBar * pat.perBeat + 0.15));
  }
  return pat ? <StrumGrid pattern={pat} active={active} /> : null;
}

function firstChange(tr: Transcription, from: string, to: string, CL: ChordLesson): Region | null {
  const ch = (tr.chords ?? []).filter(c => c.q !== 'N');
  const name = (c: Chord) => CL.vocab.find(v => v.key === keyOf(c))?.name;
  for (let i = 0; i + 1 < ch.length; i++) {
    if (name(ch[i]) === from && name(ch[i + 1]) === to) {
      const a = Math.max(0, ch[i + 1].t - Math.min(ch[i].d, 2.5)), b = ch[i + 1].t + Math.min(ch[i + 1].d, 2.5);
      return { from: a, to: b, label: `${from} → ${to}` };
    }
  }
  return null;
}

export function RhythmLearn({ CL, tr, sel, setSel, numerals, setNumerals, loopRegion }: {
  CL: ChordLesson; tr: Transcription; sel: [number, number] | null; setSel: (s: [number, number] | null) => void;
  numerals: boolean; setNumerals: (b: boolean) => void; loopRegion: (r: Region) => void;
}) {
  const loop = CL.loops[0];
  const idle = sel ? CL.bars[sel[0]]?.t0 ?? 0 : CL.bars[0]?.t0 ?? 0;
  const prompt = () => [
    'You are a patient, practical guitar teacher. A student is learning the rhythm guitar part of a song by ear.',
    'Explain how the chord progression works (the pull of each change), how to strum it with the right feel, which change is hardest and how to practise it, and give one vivid memory hook for the progression.',
    'Plain language, under 200 words, short paragraphs, no headings. The data comes from automatic chord recognition and may contain errors: say how to check doubtful chords by ear.',
    '',
    `Key: ${CL.key.name}. Tempo about ${Math.round(CL.grid.bpm)} BPM. Form: ${CL.form || 'unknown'}.`,
    `Chart, bar by bar (first 16 bars): ${CL.bars.slice(0, 16).map(b => b.slots.map(s => s.chord).join(' ')).join(' | ')}`,
    loop ? `Main loop: ${loop.chords.join(' – ')} (${loop.numerals.join(' – ')})${loop.nickname ? `, known as ${loop.nickname}` : ''}.` : '',
    CL.strum[0] ? `Strum, one bar: ${CL.strum[0].slots.map(s => s || '-').join(' ')} counted ${CL.strum[0].count.join(' ')}${CL.strum[0].name ? ` (${CL.strum[0].name})` : ''}.` : '',
    CL.capo ? `A capo on fret ${CL.capo.fret} would allow open shapes.` : '',
  ].filter(Boolean).join('\n');

  return (
    <>
      {CL.clarity < 0.5 && (
        <section class="card note-card" role="note">
          <p><b>The harmony came through unclearly here.</b> Chords under a busy solo or a dense mix are hard to read without separating the instruments. For a cleaner chart, analyse a verse or chorus where the guitar strums on its own, or fix chords in the Fix tab.</p>
        </section>
      )}
      <section class="card rhythm-hero">
        <NowChord CL={CL} tr={tr} idle={idle} />
        <div class="chart-box">
          <div class="chart-head">
            <h2>The chart</h2>
            <Seg id="numerals" label="Chord names or numbers" small value={numerals ? 'n' : 'c'} options={[{ v: 'c', label: 'Chords' }, { v: 'n', label: 'Numbers' }]} onChange={v => setNumerals(v === 'n')} />
          </div>
          <Chart CL={CL} sel={sel} onSel={(a, b) => setSel([a, b])} numerals={numerals} />
          <p class="fine">Tap a bar to loop it, shift-tap to loop several, or tap a line letter to loop the line.{sel ? ' ' : ''}{sel && <button type="button" class="link" onClick={() => setSel(null)}>Play the whole track</button>}</p>
        </div>
      </section>
      {CL.strum.length > 0 && (
        <section class="card">
          <div class="kicker">Strumming</div>
          <h2>{CL.strum[0].name ?? 'The strum pattern'}</h2>
          {CL.strum[0].about && <p class="lead-p">{CL.strum[0].about}</p>}
          <LiveStrum CL={CL} k={0} />
          <p class="fine">Down on the numbers, up on the “and”s: keep the hand moving on every slot and only touch the strings where an arrow is. Played in {CL.strum[0].bars} bar{CL.strum[0].bars === 1 ? '' : 's'} ({pct(CL.strum[0].share)} of the strummed bars).</p>
          {CL.strum[1] && <><h3>Also heard{CL.strum[1].name ? `: ${CL.strum[1].name}` : ''}</h3><LiveStrum CL={CL} k={1} /></>}
        </section>
      )}
      {loop && (
        <section class="card story">
          <div class="kicker">The progression{loop.reps > 1 ? ` · played ${loop.reps} times` : ''}</div>
          <h2>{loop.nickname ?? loop.chords.join(' – ')}</h2>
          <ol class="steps">
            {loop.chords.map((c, i) => {
              const v = CL.vocab.find(u => u.key === loop.keys[i]);
              return (
                <li key={i}>
                  <span class="st-name">{c}</span>
                  <span class="st-num">{loop.numerals[i]}</span>
                  <span class="st-role">{v?.role}</span>
                </li>
              );
            })}
          </ol>
          <p class="lead-p">{loop.story}</p>
          {loop.about && <p>{loop.about}</p>}
          {loop.relative && <p class="fine">{loop.relative}</p>}
        </section>
      )}
      <section class="card">
        <h2>The chords{CL.capo ? '' : ''}</h2>
        <div class="vocab">
          {CL.vocab.map(v => (
            <div class="vchord" key={v.key}>
              {v.shape ? <ChordBox shape={v.shape} label={`${v.name} chord shape`} /> : <div class="noshape">No shape</div>}
              <div class="v-name">{v.name}</div>
              <div class="sub">{v.numeral} · {v.role}</div>
              <div class="sub">{pct(v.share)} of the time</div>
              {v.easy?.length ? (
                <details class="easy">
                  <summary>Easier: {v.easy[0].label}</summary>
                  {v.easy.map((e, i) => (
                    <div key={i} class="easy-one">
                      <ChordBox shape={e.shape} label={`${e.label} shape`} />
                      <p class="fine">{e.note}</p>
                    </div>
                  ))}
                </details>
              ) : null}
            </div>
          ))}
        </div>
        {CL.capo && (
          <p class="capo"><b>Capo idea:</b> capo on fret {CL.capo.fret}, then play {CL.capo.shapes.map(s => `${s.shape} (sounds ${s.name})`).join(', ')}.</p>
        )}
      </section>
      {CL.changes.length > 0 && (
        <section class="card">
          <h2>The changes to drill</h2>
          <ul class="changes">
            {CL.changes.map((c, i) => {
              const r = firstChange(tr, c.from, c.to, CL);
              return (
                <li key={i}>
                  <div class="ch-top">
                    <b>{c.from} → {c.to}</b>
                    <span class="fine">{c.times} time{c.times === 1 ? '' : 's'}</span>
                    {r && <button type="button" class="secondary small" onClick={() => loopRegion(r)}>Loop it</button>}
                  </div>
                  <p>{c.tip}</p>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <section class="card">
        <h2>The song at a glance</h2>
        <Bullets items={CL.overview} max={5} />
        <Mnemonics items={CL.mnemonics} />
        {CL.drills.length > 0 && <><h3>Practice plan</h3><Bullets items={CL.drills} /></>}
        <AskClaude prompt={prompt} label="Explain these chords another way" />
      </section>
    </>
  );
}

// ------------------------------------------------------------------ chord editor (Fix tab)

const QUALS: { q: ChordQuality; label: string }[] = [
  { q: 'maj', label: 'major' }, { q: 'min', label: 'minor' }, { q: '7', label: '7' }, { q: 'm7', label: 'm7' }, { q: 'maj7', label: 'maj7' },
  { q: '5', label: '5 (power)' }, { q: 'sus2', label: 'sus2' }, { q: 'sus4', label: 'sus4' }, { q: 'dim', label: 'dim' }, { q: 'N', label: 'no chord' },
];

export function ChordFix({ CL, tr, edit }: { CL: ChordLesson; tr: Transcription; edit: (fn: (c: Chord[]) => Chord[], what: string) => void }) {
  const [at, setAt] = useState<{ t: number; label: string } | null>(null);
  const names = CL.key.flats ? FLAT_NAMES : SHARP_NAMES;
  const bpb = CL.grid.beatsPerBar || 4;
  const target = at ? chordAtTime(tr.chords ?? [], at.t) ?? (tr.chords ?? []).find(c => at.t >= c.t && at.t < c.t + c.d) : undefined;
  const set = (root: number, q: ChordQuality) => {
    if (!target) return;
    const t0 = target.t;
    edit(cs => cs.map(c => (Math.abs(c.t - t0) < 1e-4 ? { ...c, root, q, conf: 1, locked: true } : c)), 'chord');
  };
  return (
    <section class="card">
      <h2>Chords</h2>
      <p class="fine">Tap a chord in the chart, then choose what it should be. The lesson (key, loop, shapes, strum) rebuilds from your corrections.</p>
      <Chart CL={CL} sel={null} onSel={() => {}} numerals={false} edit={(bi, si) => {
        const b = CL.bars[bi], s = b.slots[si];
        const beatIdx = CL.grid.downbeat + bi * bpb + s.beat;
        const t = (CL.grid.beats[beatIdx] ?? b.t0) + 0.03;
        setAt({ t, label: `bar ${bi + 1}${b.slots.length > 1 ? `, beat ${s.beat + 1}` : ''}` });
      }} />
      {at && target && (
        <div class="editor">
          <div class="ed-title">Chord at {at.label}: <b>{target.q === 'N' ? 'no chord' : names[target.root] + (target.q === 'maj' ? '' : target.q === 'min' ? 'm' : target.q)}</b></div>
          <div class="ed-row roots">
            {names.map((n, r) => <button type="button" key={r} class={`secondary${r === target.root && target.q !== 'N' ? ' on' : ''}`} onClick={() => set(r, target.q === 'N' ? 'maj' : target.q)}>{n}</button>)}
          </div>
          <div class="ed-row">
            {QUALS.map(x => <button type="button" key={x.q} class={`secondary${x.q === target.q ? ' on' : ''}`} onClick={() => set(target.root, x.q)}>{x.label}</button>)}
          </div>
        </div>
      )}
    </section>
  );
}

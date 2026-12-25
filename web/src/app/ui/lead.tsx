// Lead and bass parts: the overview, the bass groove, phrase by phrase study (neck, tab, pitch
// curve, chunks, theory, memory hooks, drills) and the note editor used in the Fix tab.

import type { ComponentChildren } from 'preact';
import { PlayerFretboard, setNeckView, useNeckView } from './neck3d.tsx';
import { useMemo, useState } from 'preact/hooks';
import type { Groove, Lesson, Note, Part, Phrase, Transcription, Tuning } from '../../engine/types.ts';
import type { ChordLesson } from '../../engine/chordlesson.ts';
import { TECHNIQUES, studyOrder } from '../../engine/lesson.ts';
import { scaleById, spell, tonicName } from '../../engine/theory.ts';
import type { Progress } from '../store.ts';
import { AskClaude, Bullets, Mnemonics, Seg, StatBars, pct, usePos } from './common.tsx';
import { Fretboard, PitchCurve, TabStaff, type FretDot } from './svg.tsx';

export type LabelMode = 'deg' | 'name' | 'role' | 'finger';
const ROLE_CLS: Record<string, string> = { ct: 'ct', appr: 'appr', pass: 'pass', nb: 'nb', col: 'col', '': '' };

export const phraseNotes = (tr: Transcription, ph: Phrase) => ph.noteIdx.map(i => tr.notes[i]);

// ------------------------------------------------------------------ overview

export function LeadOverview({ L, part, tr, onPick, sel }: { L: Lesson; part: Part; tr: Transcription; onPick: (i: number) => void; sel: number }) {
  const tn = tonicName(L.key.tonic, L.key.quality);
  const order = useMemo(() => studyOrder(L), [L]);
  const techs = L.techniques.filter(t => t.id !== 'pick');
  return (
    <section class="card overview">
      <div class="key-line">
        <div>
          <div class="kicker">Home key</div>
          <div class="big">{tn} {L.key.quality}</div>
          <div class="sub">{scaleById(L.key.home.id).name} · {Math.round(L.grid.bpm)} BPM · {L.phrases.length} phrase{L.phrases.length === 1 ? '' : 's'}</div>
        </div>
        {L.key.confidence < 0.45 && <p class="fine">The key is a best guess; set it in Fix if it sounds wrong.</p>}
      </div>
      {techs.length > 0 && (
        <div class="chips" aria-label="Techniques heard">
          {techs.slice(0, 8).map(t => <span class="chip" key={t.id} title={TECHNIQUES[t.id]?.how}>{TECHNIQUES[t.id]?.label ?? t.id} ×{t.count}</span>)}
        </div>
      )}
      <Bullets items={L.overview} max={part === 'bass' ? 3 : 4} />
      {L.phrases.length > 2 && (
        <div class="order">
          <span class="fine">Learn in this order (easy wins first):</span>
          <div class="chips">
            {order.slice(0, 12).map(i => <button type="button" key={i} class={`chip btn${i === sel ? ' on' : ''}`} onClick={() => onPick(i)}>{i + 1}</button>)}
          </div>
        </div>
      )}
    </section>
  );
}

export function GrooveCard({ g }: { g: Groove }) {
  const roles = Object.entries(g.roles).sort((a, b) => b[1] - a[1]).slice(0, 6);
  return (
    <section class="card groove">
      <div class="kicker">The groove</div>
      <h2>{g.name}</h2>
      <p class="lead-p">{g.about}</p>
      <div class="two">
        <StatBars rows={[
          { label: 'Root on a chord change', value: g.rootOnChange, text: pct(g.rootOnChange), hot: true },
          { label: 'Notes that are chord tones', value: g.chordTones, text: pct(g.chordTones) },
          { label: 'Notes on the beat', value: g.onBeat, text: pct(g.onBeat) },
          { label: 'Notes per beat', value: Math.min(1, g.perBeat / 4), text: g.perBeat.toFixed(1) },
        ]} />
        <div>
          <div class="fine">What the notes are over each chord</div>
          <StatBars rows={roles.map(([r, v]) => ({ label: r === 'R' ? 'R (root)' : r === '8' ? '8 (octave)' : r, value: v, text: pct(v) }))} />
        </div>
      </div>
      <Bullets items={g.text} max={3} />
      <Mnemonics items={g.mnemonics} />
      {g.drills.length > 0 && <><h3>Groove drills</h3><Bullets items={g.drills} /></>}
    </section>
  );
}

// ------------------------------------------------------------------ phrase strip

export function PhraseStrip({ L, sel, onSel, progress, prefix }: { L: Lesson; sel: number; onSel: (i: number) => void; progress: Progress; prefix: string }) {
  return (
    <nav class="strip" aria-label="Phrases">
      {L.phrases.map((ph, i) => {
        const c = progress.cards[prefix + ph.id];
        return (
          <button type="button" key={ph.id} class={`pchip${i === sel ? ' on' : ''}`} onClick={() => onSel(i)} aria-current={i === sel ? 'true' : undefined}>
            <span class="pnum">{i + 1}</span>
            <span class="pname">{ph.nickname}</span>
            <span class="pdots" aria-label={`difficulty ${ph.difficulty} of 5`}>{'●'.repeat(ph.difficulty)}<span class="dim">{'●'.repeat(5 - ph.difficulty)}</span></span>
            {c && <span class="pstat">{c.reps > 0 ? `${Math.round((c.spd ?? 0.7) * 100)}%` : ''}</span>}
          </button>
        );
      })}
    </nav>
  );
}

// ------------------------------------------------------------------ phrase detail

function neckDots(notes: Note[], ph: Phrase, L: Lesson, mode: LabelMode, lo: number, hi: number, activeId: string | null): FretDot[] {
  const t = L.tuning, tonic = L.key.tonic;
  const label = (i: number) => {
    if (mode === 'finger') return notes[i].art === 'tap' ? 'T' : String(notes[i].finger ?? 0);
    return mode === 'name' ? ph.names[i] : mode === 'role' && ph.roles?.[i] ? ph.roles[i] : ph.degrees[i];
  };
  const seen = new Map<string, FretDot>();
  notes.forEach((n, i) => {
    if (n.str === undefined || n.fret === undefined) return;
    const k = `${n.str}:${n.fret}`;
    const root = ((n.p % 12) + 12) % 12 === tonic;
    const d = seen.get(k);
    if (d) {
      if (n.id === activeId) { d.active = true; d.label = label(i); }
      return;
    }
    seen.set(k, { s: n.str, f: n.fret, label: label(i), kind: root ? 'root' : 'play', active: n.id === activeId });
  });
  // the rest of the phrase's scale around it: the box the line lives in
  const steps = scaleById(ph.scale.id).steps.map(s => (ph.scale.root + s) % 12);
  for (let s = 0; s < t.strings.length; s++) {
    for (let f = Math.max(0, lo - 1); f <= hi + 1; f++) {
      const p = t.strings[s] + f, q = ((p % 12) + 12) % 12;
      if (!steps.includes(q) || seen.has(`${s}:${f}`)) continue;
      if (f === 0 && lo > 2) continue;
      const deg = mode === 'name' ? spell(p, tonic, L.key.quality) : ph.degrees.length ? degreeOf(q, tonic, L) : '';
      seen.set(`${s}:${f}`, { s, f, label: mode === 'role' || mode === 'finger' ? '' : deg, kind: q === tonic ? 'ghostRoot' : 'ghost' });
    }
  }
  return [...seen.values()];
}

const DEG = ['1', '♭2', '2', '♭3', '3', '4', '♭5', '5', '♭6', '6', '♭7', '7'];
function degreeOf(q: number, tonic: number, L: Lesson) {
  const semis = (q - tonic + 12) % 12;
  if (semis === 6 && L.key.home.id === 'lydian') return '♯4';
  return DEG[semis];
}

export function LiveNeck({ notes, ph, L, mode, lo, hi, title }: { notes: Note[]; ph: Phrase; L: Lesson; mode: LabelMode; lo: number; hi: number; title: string }) {
  const pos = usePos();
  const active = pos === null ? null : notes.find(n => pos >= n.t && pos < n.t + n.d)?.id ?? null;
  const dots = useMemo(() => neckDots(notes, ph, L, mode, lo, hi, active), [notes, ph, L, mode, lo, hi, active]);
  const view = useNeckView();
  return view === 'player'
    ? <PlayerFretboard tuning={L.tuning} dots={dots} lo={lo} hi={hi} title={title} />
    : <Fretboard tuning={L.tuning} dots={dots} lo={lo} hi={hi} title={title} />;
}

/** Diagram or player's eye: one choice for every neck in the app (key V). */
export function NeckViewSwitch() {
  const view = useNeckView();
  return <Seg id="neckview" label="Neck view" small value={view} options={[{ v: 'flat', label: 'Diagram', hint: 'Flat, like a chord chart (V)' }, { v: 'player', label: "Player's eye", hint: 'The neck as you see it looking down at your guitar (V)' }]} onChange={setNeckView} />;
}

export function LiveTab(props: Omit<Parameters<typeof TabStaff>[0], 'pos'>) {
  const pos = usePos();
  return <TabStaff {...props} pos={pos} />;
}
function LiveCurve(props: Omit<Parameters<typeof PitchCurve>[0], 'pos'>) {
  const pos = usePos();
  return <PitchCurve {...props} pos={pos} />;
}

export function tabRows(ph: Phrase, part: Part): { label: string; cells: string[]; cls?: string[] }[] {
  const rows: { label: string; cells: string[]; cls?: string[] }[] = [
    { label: 'Note', cells: ph.names },
    { label: 'Deg.', cells: ph.degrees },
  ];
  if (ph.roles?.some(r => r)) rows.push({ label: 'Over', cells: ph.roles.map(r => r || '·'), cls: (ph.fn ?? []).map(f => ROLE_CLS[f ?? ''] ?? '') });
  if (part === 'bass' && rows.length === 3) rows.push(rows.splice(1, 1)[0]);
  return rows;
}

export function PhraseDetail({ tr, L, part, sel, chunk, setChunk, mode, setMode, onJump, chordLesson, practise }: {
  tr: Transcription; L: Lesson; part: Part; sel: number; chunk: number | null; setChunk: (c: number | null) => void;
  mode: LabelMode; setMode: (m: LabelMode) => void; onJump: (i: number) => void; chordLesson: ChordLesson | null;
  practise: (chunk: number | null, speed: number) => void;
}) {
  const ph = L.phrases[sel];
  const notes = useMemo(() => (ph ? phraseNotes(tr, ph) : []), [tr, ph]);
  const [curve, setCurve] = useState<boolean | null>(null);
  if (!ph) return <section class="card"><p>No notes were found in this part. Try another section or part.</p></section>;
  const fretted = notes.filter(n => n.fret !== undefined);
  const frets = fretted.map(n => n.fret!).filter(f => f > 0);
  const lo = frets.length ? Math.min(...frets) : 1, hi = frets.length ? Math.max(...frets) : 4;
  const span = Math.max(4, hi - lo + 2);
  const winLo = Math.max(1, lo - 1), winHi = winLo + span;
  const gestures = ph.techniques.some(t => ['bend', 'vibrato', 'slide', 'dive', 'prebend', 'release'].includes(t.id));
  const showCurve = curve ?? gestures;
  const scalePcs = scaleById(ph.scale.id).steps.map(s => (ph.scale.root + s) % 12);
  const tn = tonicName(L.key.tonic, L.key.quality);
  const bars = Math.max(1, Math.round(((ph.t1 - ph.t0) * L.grid.bpm) / 60 / (L.grid.beatsPerBar || 4)));
  const modes: { v: LabelMode; label: string }[] = [{ v: 'deg', label: 'Degrees' }, { v: 'name', label: 'Notes' }];
  modes.push({ v: 'finger', label: 'Fingers' });
  if (ph.roles?.some(r => r)) modes.push({ v: 'role', label: 'Over chord' });
  const chunks = ph.chunks.length > 1 ? ph.chunks : [];

  const prompt = () => {
    const S = L.tuning.strings.length;
    const lines = notes.map((n, i) => {
      const tech = [n.art === 'pick' ? 'picked' : n.art === 'legato' ? 'legato' : n.art === 'slide' ? 'slid into' : n.art === 'tap' ? 'tapped' : n.art === 'hammer' ? 'hammer-on' : 'pull-off'];
      if (n.bend) tech.push(`bent up ${n.bend} semitone${n.bend === 1 ? '' : 's'}${n.release ? ' and released' : ''}`);
      if (n.vib) tech.push('vibrato');
      if (n.harm) tech.push('harmonic');
      const where = n.str !== undefined ? `string ${S - n.str}, fret ${n.fret}` : '';
      const over = ph.under?.[i] ? `, over ${ph.under[i]} as ${ph.roles?.[i] || '?'}` : '';
      return `${i + 1}. ${ph.names[i]} (${ph.degrees[i]}) ${where}, ${tech.join(', ')}${over}`;
    });
    return [
      'You are a patient, practical music teacher. A student is learning this phrase by ear from a recording.',
      'Explain how it sounds (its shape and mood), why it works over the harmony, how to play it (fingering, picking, slurs, bends), and give one vivid memory hook.',
      'Plain language, under 200 words, short paragraphs, no headings. The data comes from automatic transcription and may contain small errors: if something looks odd, say how to check it by ear.',
      '',
      `Instrument: ${part === 'bass' ? 'bass guitar' : 'electric guitar, lead'}. Key: ${tn} ${L.key.quality}. Home scale: ${scaleById(L.key.home.id).name}. Tempo about ${Math.round(L.grid.bpm)} BPM.`,
      `Phrase ${sel + 1} of ${L.phrases.length}, "${ph.nickname}" (${ph.name}), difficulty ${ph.difficulty}/5, up to ${ph.speed} notes per second, frets ${lo}–${hi}${ph.position.box ? ` (${ph.position.box})` : ''}. Scale: ${ph.scale.name}.`,
      'Notes in order (string 1 is the highest):',
      ...lines,
      ph.insight.length ? `Notes already shown to the student: ${ph.insight.join(' ')}` : '',
    ].join('\n');
  };

  // the analysis' observations, sorted into the step where a learner needs each one
  const bucket = (re: RegExp) => ph.insight.filter(x => re.test(x));
  const hear = bucket(/^(Starts on|It ends on|The note that rings longest|Rhythm:|\d+% of the moves)/);
  const where = bucket(/^(Position:|Lives in)/);
  const why = ph.insight.filter(x => !hear.includes(x) && !where.includes(x));
  const box = ph.position.box ? ` (${ph.position.box})` : '';
  const techs = ph.techniques.filter(t => t.id !== 'pick' && TECHNIQUES[t.id]);
  const techNames = techs.map(t => (t.count === 1 ? TECHNIQUES[t.id].label : TECHNIQUES[t.id].plural));
  const ladder = [0.6, 0.75, 0.9, 1];
  const steps: { id: string; title: string; goal: string; body: ComponentChildren }[] = [
    {
      id: 'listen', title: 'Listen until you can sing it', goal: 'Ear first: if you can hum it, your hands will find it faster.',
      body: <>
        <p>Play the phrase three times without touching your instrument. Then hum it along with the recording.{techNames.length ? ` Listen for the ${techNames.join(', ')}: each has its own sound before it has a fingering.` : ''}</p>
        {hear.length > 0 && <><p class="fine">What to listen for:</p><Bullets items={hear} /></>}
        <div class="lstep-acts"><button type="button" class="secondary small" onClick={() => practise(null, 1)}>Play it at full speed</button></div>
      </>,
    },
    {
      id: 'find', title: 'Find it on the neck', goal: 'Know where your hand sits before you play a note.',
      body: <>
        <p>{frets.length ? `The phrase uses frets ${lo}–${hi}${box}.` : 'It uses open strings.'} The filled dots show the notes of the phrase. The outlines show the rest of the {ph.scale.name}. Play the scale shape once, slowly, saying the note names or the degrees out loud.</p>
        <LiveNeck notes={notes} ph={ph} L={L} mode={mode} lo={winLo} hi={winHi} title={`Neck diagram for phrase ${sel + 1}`} />
        <div class="neck-head">
          <Seg id="labels" label="Labels on the neck" small value={mode} options={modes} onChange={setMode} />
          <NeckViewSwitch />
          <span class="fine">{mode === 'finger' ? '1 index · 2 middle · 3 ring · 4 little · 0 open · T tap' : `Filled: notes played · outlined: the rest of the scale · squares: ${tn}`}</span>
        </div>
        {where.length > 0 && <Bullets items={where} />}
      </>,
    },
    {
      id: 'chunks', title: chunks.length ? 'Learn it in small pieces' : 'Learn it slowly', goal: 'Small pieces, slow and clean: speed comes later, by itself.',
      body: <>
        <p>{chunks.length
          ? `The phrase splits into ${chunks.length} pieces. Loop one at 60% until you play it three times in a row without a slip, then the next. Finally join them.`
          : 'Loop it at 60% until you play it three times in a row without a slip.'} Read the tab with the counting under it: say the counting while you play.</p>
        {chunks.length > 0 && (
          <div class="chunks">
            <Seg id="chunks" label="Piece to show" small value={chunk ?? -1}
              options={[{ v: -1, label: 'Whole' }, ...chunks.map((c, i) => ({ v: i, label: `${c.from + 1}–${c.to}` }))]}
              onChange={v => setChunk(v === -1 ? null : v)} />
            <button type="button" class="secondary small" onClick={() => practise(chunk, 0.6)}>Loop {chunk === null ? 'the phrase' : 'this piece'} at 60%</button>
          </div>
        )}
        {chunks.length === 0 && <div class="lstep-acts"><button type="button" class="secondary small" onClick={() => practise(null, 0.6)}>Loop it at 60%</button></div>}
        <LiveTab notes={notes} tuning={L.tuning} beats={L.grid.beats} bpb={L.grid.beatsPerBar || 4} downbeat={L.grid.downbeat}
          sel={null} rows={tabRows(ph, part)} counts={ph.rhythm.filter(c => c.syllables.replace(/[·\s]/g, '')).map(c => ({ beat: c.beat, text: c.syllables }))}
          title={`Tab for phrase ${sel + 1}`} />
        {ph.roles?.some(r => r) && <p class="fine legend-line">Over: the note's interval above the chord underneath. <b class="ct">Chord tone</b> · <b class="appr">approach</b> · <b class="pass">passing</b> · <b class="col">colour</b></p>}
        <details class="curve-box" open={showCurve} onToggle={e => setCurve((e.currentTarget as HTMLDetailsElement).open)}>
          <summary>Pitch shape: how far each bend goes, and how wide the vibrato is</summary>
          {showCurve && <LiveCurve notes={notes} scale={scalePcs} nameOf={p => spell(p, L.key.tonic, L.key.quality)} title={`Pitch over time for phrase ${sel + 1}`} />}
        </details>
        {techs.length > 0 && <><p class="fine">How to play the techniques in it:</p><Bullets items={techs.map(t => `${TECHNIQUES[t.id].label[0].toUpperCase()}${TECHNIQUES[t.id].label.slice(1)}: ${TECHNIQUES[t.id].how}`)} /></>}
        {ph.drills.length > 0 && <><p class="fine">Drills for the hard parts:</p><Bullets items={ph.drills} /></>}
      </>,
    },
    {
      id: 'why', title: 'Understand why it works', goal: 'Knowing the reason turns a lick you copied into a choice you can make.',
      body: <>
        <Bullets items={why.length ? why : ph.insight} max={5} />
        {chordLesson && chordLesson.clarity >= 0.5 && <HarmonyLine ph={ph} chordLesson={chordLesson} />}
        {ph.echoes.length > 0 && (
          <p class="fine">You have met this material before: phrase{ph.echoes.length > 1 ? 's' : ''} {ph.echoes.map((e, k) => <span key={e}>{k ? ', ' : ''}<button type="button" class="link" onClick={() => onJump(e)}>{e + 1}</button></span>)}. Compare them.</p>
        )}
      </>,
    },
    {
      id: 'remember', title: 'Fix it in memory', goal: 'Give it a name and a story, so it comes back tomorrow.',
      body: <>
        <p>Say these out loud once while you play. Then play the phrase from memory, without looking at the tab.</p>
        <Mnemonics items={ph.mnemonics} />
      </>,
    },
    {
      id: 'speed', title: 'Bring it up to speed', goal: 'Climb one step only after three clean plays in a row.',
      body: <>
        <p>Use the ladder. If you slip twice, step back down: the slow version is what your hands are memorising.</p>
        <div class="lstep-acts ladder">{ladder.map(v => <button type="button" key={v} class="secondary small" onClick={() => practise(null, v)}>{Math.round(v * 100)}%</button>)}</div>
        <p class="fine">Then play it with the whole song: choose <b>Whole track</b> at the bottom, and the lesson will follow the solo as it plays.</p>
      </>,
    },
    ...(ph.variations.length ? [{ id: 'own', title: 'Make it yours', goal: 'Change one thing at a time; keep what sounds like you.', body: <Bullets items={ph.variations} /> }] : []),
  ];
  const [done, toggle] = useSteps(ph.id);
  const next = steps.find(x => !done.has(x.id))?.id;

  return (
    <section class="card phrase" aria-label={`Phrase ${sel + 1}`}>
      <header class="ph-head">
        <div>
          <div class="kicker">Phrase {sel + 1} of {L.phrases.length} · {ph.name}</div>
          <h2>{ph.nickname}</h2>
        </div>
        <div class="facts">
          <span title="Difficulty">{'●'.repeat(ph.difficulty)}<span class="dim">{'●'.repeat(5 - ph.difficulty)}</span></span>
          <span>{ph.speed} notes/s</span>
          <span>{bars} bar{bars === 1 ? '' : 's'}</span>
          <span>{frets.length ? `frets ${lo}–${hi}` : 'open strings'}{ph.position.box ? ` · ${ph.position.box}` : ''}</span>
          <span>{ph.scale.name}</span>
        </div>
      </header>
      <p class="lstep-progress" aria-live="polite">{done.size >= steps.length ? 'All steps done. Rate it in Practice so it comes back at the right time.' : `Step ${steps.findIndex(x => x.id === next) + 1} of ${steps.length} · ${done.size} done`}</p>
      <ol class="lsteps">
        {steps.map((st, i) => (
          <li key={st.id} class={`lstep${done.has(st.id) ? ' done' : ''}${st.id === next ? ' next' : ''}`}>
            <details open={st.id === next || (i < 3 && !done.has(st.id))}>
              <summary>
                <span class="lstep-n" aria-hidden="true">{done.has(st.id) ? '✓' : i + 1}</span>
                <span class="lstep-t">{st.title}<span class="lstep-goal">{st.goal}</span></span>
              </summary>
              <div class="lstep-body">
                {st.body}
                <label class="check step-done"><input type="checkbox" checked={done.has(st.id)} onChange={() => toggle(st.id)} /> I can do this</label>
              </div>
            </details>
          </li>
        ))}
      </ol>
      <AskClaude prompt={prompt} label="Explain this phrase another way" />
    </section>
  );
}

/** Which steps of a phrase the learner has ticked, kept in this browser. */
function useSteps(phraseId: string): [Set<string>, (id: string) => void] {
  const key = 'woodshed-steps';
  const read = (): Record<string, string[]> => { try { return JSON.parse(localStorage.getItem(key) ?? '{}') ?? {}; } catch { return {}; } };
  const [all, setAll] = useState<Record<string, string[]>>(read);
  const done = new Set(Array.isArray(all[phraseId]) ? all[phraseId].filter(x => typeof x === 'string') : []);
  const toggle = (id: string) => {
    const cur = new Set(done);
    if (cur.has(id)) cur.delete(id); else cur.add(id);
    const next = { ...all, [phraseId]: [...cur] };
    setAll(next);
    try { localStorage.setItem(key, JSON.stringify(next)); } catch { /* storage full or blocked: keep it for this session */ }
  };
  return [done, toggle];
}

function HarmonyLine({ ph, chordLesson }: { ph: Phrase; chordLesson: ChordLesson }) {
  const bars = chordLesson.bars.filter(b => b.t1 > ph.t0 && b.t0 < ph.t1);
  if (!bars.length) return null;
  return (
    <p class="fine harmony">Chords under this phrase: {bars.map(b => b.slots.map(s => s.chord).join(' ')).join(' | ')}</p>
  );
}

// ------------------------------------------------------------------ note editor (Fix tab)

export function positionsFor(p: number, t: Tuning): { s: number; f: number }[] {
  const out: { s: number; f: number }[] = [];
  t.strings.forEach((o, s) => { const f = p - o; if (f >= 0 && f <= 24) out.push({ s, f }); });
  return out;
}

export function NoteFix({ tr, L, part, sel, setSel, edit }: {
  tr: Transcription; L: Lesson; part: Part; sel: number; setSel: (i: number) => void;
  edit: (fn: (notes: Note[]) => Note[], what: string) => void;
}) {
  const [noteId, setNoteId] = useState<string | null>(null);
  const ph = L.phrases[sel];
  const notes = ph ? phraseNotes(tr, ph) : [];
  const li = notes.findIndex(n => n.id === noteId);
  const n = li >= 0 ? notes[li] : undefined;
  const S = L.tuning.strings.length;
  // the new note is built from the note as shown (with its fingering), then replaces it by id
  const apply = (fn: (x: Note) => Note | null, what: string) => {
    if (!n) return;
    const id = n.id, y = fn({ ...n });
    edit(ns => ns.flatMap(x => (x.id !== id ? [x] : y ? [y] : [])), what);
  };
  const repitch = (d: number) => apply(x => {
    const p = Math.max(20, Math.min(100, x.p + d));
    const opts = positionsFor(p, L.tuning);
    const keep = opts.find(o => o.s === x.str) ?? opts.sort((a, b) => Math.abs(a.f - (x.fret ?? 5)) - Math.abs(b.f - (x.fret ?? 5)))[0];
    const y: Note = { ...x, p, locked: true };
    if (keep) { y.str = keep.s; y.fret = keep.f; } else { delete y.str; delete y.fret; }
    return y;
  }, 'pitch');
  return (
    <section class="card">
      <h2>Notes</h2>
      <p class="fine">Pick a phrase, tap a note in the tab, then correct it. Edited notes are kept as you set them when the lesson is rebuilt.</p>
      <div class="strip compact">
        {L.phrases.map((p, i) => <button type="button" key={p.id} class={`pchip${i === sel ? ' on' : ''}`} onClick={() => { setSel(i); setNoteId(null); }}><span class="pnum">{i + 1}</span></button>)}
      </div>
      {ph && (
        <TabStaff notes={notes} tuning={L.tuning} beats={L.grid.beats} bpb={L.grid.beatsPerBar || 4} downbeat={L.grid.downbeat}
          pos={null} sel={li >= 0 ? li : null} onSel={i => setNoteId(notes[i].id)} rows={tabRows(ph, part)} title={`Editable tab for phrase ${sel + 1}`} />
      )}
      {n ? (
        <div class="editor">
          <div class="ed-title">Note {li + 1}: <b>{ph.names[li]}</b> ({ph.degrees[li]}){n.str !== undefined ? ` on string ${S - n.str}, fret ${n.fret}` : ''}</div>
          <div class="ed-row">
            <span class="ed-l">Pitch</span>
            <button type="button" class="secondary" onClick={() => repitch(-1)}>Half step down</button>
            <button type="button" class="secondary" onClick={() => repitch(1)}>Half step up</button>
            <button type="button" class="secondary" onClick={() => repitch(-12)}>Octave down</button>
            <button type="button" class="secondary" onClick={() => repitch(12)}>Octave up</button>
          </div>
          <div class="ed-row">
            <span class="ed-l">Where</span>
            {positionsFor(n.p, L.tuning).map(o => (
              <button type="button" key={o.s} class={`secondary${o.s === n.str ? ' on' : ''}`} onClick={() => apply(x => ({ ...x, str: o.s, fret: o.f, locked: true }), 'position')}>
                String {S - o.s}, fret {o.f}
              </button>
            ))}
          </div>
          <div class="ed-row">
            <label class="ed-l" for="ed-art">Attack</label>
            <select id="ed-art" value={n.art} onChange={e => apply(x => ({ ...x, art: (e.currentTarget as HTMLSelectElement).value as Note['art'], locked: true }), 'attack')}>
              <option value="pick">Picked</option><option value="hammer">Hammer-on</option><option value="pull">Pull-off</option>
              <option value="slide">Slide</option><option value="tap">Tap</option><option value="legato">Legato</option>
            </select>
            <label class="ed-l" for="ed-bend">Bend</label>
            <select id="ed-bend" value={String(n.bend ?? 0)} onChange={e => apply(x => {
              const b = Number((e.currentTarget as HTMLSelectElement).value);
              const y = { ...x, locked: true };
              if (b) y.bend = b; else { delete y.bend; delete y.release; delete y.prebend; }
              return y;
            }, 'bend')}>
              <option value="0">None</option><option value="1">Half step</option><option value="2">Whole step</option><option value="3">Step and a half</option><option value="4">Two steps</option>
            </select>
            <label class="check"><input type="checkbox" id="ed-vib" checked={!!n.vib} onChange={e => apply(x => {
              const y = { ...x, locked: true };
              if ((e.currentTarget as HTMLInputElement).checked) y.vib = { rate: 5.5, depth: 0.6, kind: 'finger' }; else delete y.vib;
              return y;
            }, 'vibrato')} /> Vibrato</label>
          </div>
          <div class="ed-row">
            <button type="button" class="danger" onClick={() => { apply(() => null, 'delete'); setNoteId(null); }}>Delete this note</button>
          </div>
        </div>
      ) : ph ? <p class="fine">No note selected.</p> : null}
    </section>
  );
}

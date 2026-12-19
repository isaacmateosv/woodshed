// Stage view: what you need with the instrument in your hands, big enough to read from a metre
// away. One phrase (or bar range) at a time, huge controls, and every control on a key, so a
// keyboard or a page-turner pedal can drive it without putting the instrument down.

import { useEffect, useMemo, useRef } from 'preact/hooks';
import type { Lesson, Part, Transcription } from '../../engine/types.ts';
import type { ChordLesson } from '../../engine/chordlesson.ts';
import { LiveNeck, LiveTab, phraseNotes, tabRows } from './lead.tsx';
import { NowChord } from './rhythm.tsx';
import { usePos } from './common.tsx';
import type { Region } from './rhythm.tsx';

// each entry: groups of keys that do the same thing (shown with "or"), and what they do
export const SHORTCUTS: { keys: string[][]; text: string }[] = [
  { keys: [['Space']], text: 'Play or stop' },
  { keys: [['←', '→'], ['Page Up', 'Page Down']], text: 'Previous or next phrase (bars for rhythm). Page-turner pedals send Page Up and Page Down.' },
  { keys: [['−', '+'], ['[', ']']], text: 'Slower or faster, 5% at a time' },
  { keys: [['L']], text: 'Loop on or off' },
  { keys: [['W']], text: 'Whole track or just the phrase' },
  { keys: [['S']], text: 'Sound: recording or synth' },
  { keys: [['X']], text: 'Mix: bring the part forward, or add the synth guide' },
  { keys: [['C']], text: 'Count-in on or off' },
  { keys: [['M']], text: 'Metronome click on or off' },
  { keys: [['1', '2', '3']], text: 'Solo, rhythm or bass' },
  { keys: [['F']], text: 'Stage view on or off' },
  { keys: [['V']], text: "Neck view: diagram or player's eye" },
  { keys: [['?']], text: 'This list' },
];

export function Shortcuts() {
  return (
    <dl class="keys">
      {SHORTCUTS.map(({ keys, text }) => (
        <div key={text}>
          <dt>{keys.map((g, i) => <span key={i}>{i ? <span class="or"> or </span> : null}{g.map(k => <kbd key={k}>{k}</kbd>)}</span>)}</dt>
          <dd>{text}</dd>
        </div>
      ))}
    </dl>
  );
}

function firstChord(tr: Transcription, region: Region): number {
  const c = (tr.chords ?? []).find(c => c.q !== 'N' && c.t + c.d > region.from && c.t < region.to);
  return c ? Math.max(c.t, region.from) + 0.01 : region.from + 0.01;
}

function Progress({ region }: { region: Region }) {
  const pos = usePos();
  const f = pos === null ? 0 : Math.max(0, Math.min(1, (pos - region.from) / Math.max(0.01, region.to - region.from)));
  return <div class="stage-prog" aria-hidden="true"><div style={{ width: `${f * 100}%` }} /></div>;
}

export function Stage({ part, tr, L, CL, sel, region, playing, busy, speed, loop, onPlay, onStep, onSpeed, onLoop, onClose, partLabel }: {
  part: Part; tr: Transcription; L: Lesson | null; CL: ChordLesson | null; sel: number; region: Region;
  playing: boolean; busy: string; speed: number; loop: boolean; partLabel: string;
  onPlay: () => void; onStep: (d: number) => void; onSpeed: (d: number) => void; onLoop: () => void; onClose: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => { ref.current?.focus(); }, []);
  const ph = part !== 'rhythm' && L ? L.phrases[sel] : undefined;
  const notes = useMemo(() => (ph ? phraseNotes(tr, ph) : []), [tr, ph]);
  const frets = notes.filter(n => n.fret !== undefined && n.fret > 0).map(n => n.fret!);
  const lo = frets.length ? Math.min(...frets) : 1, hi = frets.length ? Math.max(...frets) : 4;
  const winLo = Math.max(1, lo - 1), winHi = winLo + Math.max(4, hi - lo + 2);
  const next = ph && L ? L.phrases[sel + 1] : undefined;
  return (
    <div class="stage" role="dialog" aria-modal="true" aria-label="Stage view" ref={ref} tabIndex={-1}>
      <div class="stage-top">
        <div class="stage-meta">{partLabel} · {Math.round(speed * 100)}% speed{loop ? ' · looping' : ''}</div>
        <button type="button" class="ghost stage-close" onClick={onClose} aria-label="Close stage view (F or Escape)">Close <kbd>F</kbd></button>
      </div>
      <div class="stage-body">
        {ph && L ? (
          <>
            <div class="stage-kicker">Phrase {sel + 1} of {L.phrases.length}</div>
            <h2 class="stage-title">{ph.nickname}</h2>
            <div class="stage-sub">{ph.name} · {ph.scale.name}{ph.position.box ? ` · ${ph.position.box}` : ''}</div>
            <div class="stage-tab">
              <LiveTab notes={notes} tuning={L.tuning} beats={L.grid.beats} bpb={L.grid.beatsPerBar || 4} downbeat={L.grid.downbeat}
                sel={null} rows={tabRows(ph, part).slice(0, 2)} counts={ph.rhythm.filter(c => c.syllables.replace(/[·\s]/g, '')).map(c => ({ beat: c.beat, text: c.syllables }))}
                title={`Tab for phrase ${sel + 1}`} />
            </div>
            <div class="stage-neck"><LiveNeck notes={notes} ph={ph} L={L} mode="deg" lo={winLo} hi={winHi} title={`Neck for phrase ${sel + 1}`} /></div>
            {next && <div class="stage-next">Next: <b>{next.nickname}</b></div>}
          </>
        ) : CL ? (
          <>
            <div class="stage-kicker">{region.label}</div>
            <div class="stage-chord"><NowChord CL={CL} tr={tr} idle={firstChord(tr, region)} /></div>
          </>
        ) : <p class="stage-sub">Nothing to show for this part.</p>}
      </div>
      <Progress region={region} />
      <div class="stage-controls" role="group" aria-label="Playback">
        <button type="button" class="stage-btn" onClick={() => onStep(-1)} aria-label="Previous"><span aria-hidden="true">⏮</span><small>Prev</small></button>
        <button type="button" class="stage-btn" onClick={() => onSpeed(-0.05)} aria-label="Slower"><span aria-hidden="true">−</span><small>Slower</small></button>
        <button type="button" class={`stage-btn play${playing ? ' on' : ''}`} onClick={onPlay} aria-label={playing ? 'Stop' : 'Play'}>
          <svg viewBox="0 0 24 24" width="40" height="40" aria-hidden="true">{playing ? <rect x="6" y="6" width="12" height="12" rx="1.5" class="fill" /> : <path d="M8 5 L19 12 L8 19 Z" class="fill" />}</svg>
          <small>{busy || (playing ? 'Stop' : 'Play')}</small>
        </button>
        <button type="button" class="stage-btn" onClick={() => onSpeed(0.05)} aria-label="Faster"><span aria-hidden="true">+</span><small>Faster</small></button>
        <button type="button" class="stage-btn" onClick={() => onStep(1)} aria-label="Next"><span aria-hidden="true">⏭</span><small>Next</small></button>
        <button type="button" class={`stage-btn${loop ? ' on' : ''}`} aria-pressed={loop} onClick={onLoop}><span aria-hidden="true">⟲</span><small>Loop</small></button>
      </div>
      <div class="stage-hint">Space play · ← → phrase · − + speed · L loop · F close</div>
    </div>
  );
}

// The mix: how loud the studied part is next to the rest of the recording. The browser has no
// stems, so "focus" is an EQ shaped around where the part lives in a mix, and the "guide" is the
// decoded part played by the synth, in sync, over the recording.
import { MIX_PRESETS, presetOf, type Mix } from '../audio.ts';
import type { Part } from '../../engine/types.ts';

export const mixSummary = (m: Mix) => MIX_PRESETS.find(p => p.id === presetOf(m))?.label ?? 'Custom mix';

const WHERE: Record<Part, string> = {
  lead: 'Lifts 1–4 kHz, where a solo guitar cuts through, and turns down the bass and drums underneath.',
  rhythm: 'Lifts the low mids where strummed chords sit, and tames the cymbals and the low end.',
  bass: 'Lifts the low end where the bass lives, and turns down the guitars and vocals above it.',
};

function Slider({ id, label, hint, value, onInput }: { id: string; label: string; hint: string; value: number; onInput: (v: number) => void }) {
  return (
    <div class="mix-row">
      <label for={id}>{label}</label>
      <input id={id} type="range" min={0} max={100} step={5} value={Math.round(value * 100)} aria-describedby={`${id}-hint`}
        onInput={e => onInput(Number((e.currentTarget as HTMLInputElement).value) / 100)} />
      <output for={id}>{Math.round(value * 100)}%</output>
      <p class="fine" id={`${id}-hint`}>{hint}</p>
    </div>
  );
}

export function MixPanel({ mix, onChange, part, partLabel, hasRecording, synth, onRecording }: {
  mix: Mix; onChange: (m: Mix) => void; part: Part; partLabel: string; hasRecording: boolean; synth: boolean; onRecording: () => void;
}) {
  const cur = presetOf(mix);
  if (!hasRecording) {
    return <p>The mix shapes the recording, and this track has none attached. Attach the track (Library, then the track) to hear it with the {partLabel.toLowerCase()} brought forward.</p>;
  }
  return (
    <div class="mix">
      {synth && (
        <div class="note-box">
          <p>You are hearing the synth on its own. The mix applies to the recording.</p>
          <button type="button" class="secondary small" onClick={onRecording}>Play the recording</button>
        </div>
      )}
      <div class="mix-presets" role="radiogroup" aria-label="Mix presets">
        {MIX_PRESETS.map(p => (
          <button key={p.id} type="button" role="radio" aria-checked={cur === p.id} class={`mix-preset${cur === p.id ? ' on' : ''}`} onClick={() => onChange(p.mix)}>
            <strong>{p.label}</strong>
            <span>{p.hint}</span>
          </button>
        ))}
      </div>
      <Slider id="mix-focus" label={`Bring the ${partLabel.toLowerCase()} forward`} hint={WHERE[part]} value={mix.focus} onInput={v => onChange({ ...mix, focus: v })} />
      <Slider id="mix-guide" label="Synth guide" hint="Plays what was decoded over the recording, in time, so you can hear exactly which notes to follow. Wrong notes here are transcription mistakes: fix them in Fix." value={mix.guide} onInput={v => onChange({ ...mix, guide: v })} />
      <Slider id="mix-rec" label="Recording" hint="Turn it down to hear more of the guide; at 0% only the guide plays." value={mix.rec} onInput={v => onChange({ ...mix, rec: v })} />
      <p class="fine">The browser cannot split a mix into separate instruments, so the focus is a tone shape, not a stem. For a true solo, the Woodshed command-line app splits the track into separate instruments on your computer.</p>
    </div>
  );
}

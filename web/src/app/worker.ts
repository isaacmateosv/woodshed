// The engine's worker: analysis, synth rendering and the examples' audio all run here so the page
// stays responsive. Audio arrives as a transferred Float32Array and never leaves the device.
import { transcribe } from '../engine/transcribe.ts';
import type { RenderOptions } from '../engine/synth.ts';
import type { StrumEvent, StrumRenderOptions } from '../engine/strumsynth.ts';
import { voiceNotes, voiceStrums } from '../engine/voice.ts';
import { tuningById } from '../engine/fretboard.ts';
import { exampleAudio } from './examples.ts';
import type { Chord, Note, Part, Settings } from '../engine/types.ts';

export type WorkerJob =
  | { type: 'analyse'; samples: Float32Array; settings: Settings; title: string; id: string }
  | { type: 'render'; rid: number; kind: 'notes'; notes: Note[]; opts: RenderOptions }
  | { type: 'render'; rid: number; kind: 'strums'; chords: Chord[]; strums: StrumEvent[]; tuning: string; opts: StrumRenderOptions }
  | { type: 'example'; rid: number; part: Part; sr: number };

const post = (m: unknown, transfer: Transferable[] = []) => (self as unknown as Worker).postMessage(m, transfer);

self.onmessage = (e: MessageEvent<WorkerJob>) => {
  const job = e.data;
  try {
    if (job.type === 'analyse') {
      let last = 0;
      const tr = transcribe({ samples: job.samples, settings: job.settings, title: job.title, id: job.id }, (stage, frac) => {
        const now = Date.now();
        if (now - last > 120 || frac >= 1) { last = now; post({ type: 'progress', stage, frac }); }
      });
      post({ type: 'done', tr });
    } else if (job.type === 'render') {
      const out = job.kind === 'notes'
        ? voiceNotes(job.notes, job.opts)
        : voiceStrums(job.chords, job.strums, tuningById(job.tuning), job.opts);
      post({ type: 'rendered', rid: job.rid, samples: out }, [out.buffer]);
    } else if (job.type === 'example') {
      const out = exampleAudio(job.part, job.sr);
      post({ type: 'rendered', rid: job.rid, samples: out }, [out.buffer]);
    }
  } catch (err) {
    post({ type: 'error', rid: 'rid' in job ? job.rid : undefined, message: err instanceof Error ? err.message : String(err) });
  }
};

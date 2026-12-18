// The two sheets: "New analysis" (track, part, section, tuning) and the Library of saved songs.

import { useEffect, useRef, useState } from 'preact/hooks';
import type { ChannelMode, Part, Settings, Transcription } from '../../engine/types.ts';
import { TUNINGS } from '../../engine/fretboard.ts';
import { ANALYSIS_SR, MAX_FILE_MB, MAX_REGION_S, MediaPlayer, analysisSignal, decodeFile, peaks } from '../audio.ts';
import { cleanSong, fingerprint, newId, sameTrack, type SongDoc } from '../store.ts';
import { Seg, fmtTime } from './common.tsx';
import { Waveform } from './svg.tsx';

export interface AudioSrc { url: string; offset: number; file?: File; buf?: AudioBuffer }
export interface NewInit { file: File; buf: AudioBuffer; url: string; a: number; b: number; channel: ChannelMode; title: string; part?: Part; group?: string; tuning?: string }
export type Analyse = (samples: Float32Array, settings: Settings, title: string, id: string, onProgress: (stage: string, frac: number) => void) => Promise<Transcription>;

export const PARTS: { v: Part; label: string; about: string }[] = [
  { v: 'lead', label: 'Solo / lead', about: 'Solos, riffs and melodies: tab, scales, techniques, phrase by phrase.' },
  { v: 'rhythm', label: 'Rhythm guitar', about: 'Chords and strumming: the chart, shapes, the strum pattern, change drills.' },
  { v: 'bass', label: 'Bass', about: 'The bass line and how it locks to the chords: tab, groove, each note’s job.' },
];

const AUDIO_EXT = /\.(mp3|wav|m4a|aac|flac|ogg|oga|opus|mp4|m4v|mov|webm|aif|aiff|caf)$/i;

export function NewAnalysis({ init, analyse, cancel, onDone, storeNote }: {
  init: NewInit | null; analyse: Analyse; cancel: () => void;
  onDone: (docs: SongDoc[], audio: AudioSrc) => void; storeNote: string;
}) {
  const [file, setFile] = useState<File | null>(init?.file ?? null);
  const [buf, setBuf] = useState<AudioBuffer | null>(init?.buf ?? null);
  const [url, setUrl] = useState<string | null>(init?.url ?? null);
  const [pk, setPk] = useState<number[]>(() => (init?.buf ? peaks(init.buf, 240) : []));
  const [a, setA] = useState(init?.a ?? 0);
  const [b, setB] = useState(init?.b ?? 0);
  // all three parts by default; one part when adding a missing part to a track
  const [parts, setParts] = useState<Set<Part>>(() => new Set(init?.part ? [init.part] : PARTS.map(p => p.v)));
  const [gTuning, setGTuning] = useState(init?.part !== 'bass' && init?.tuning ? init.tuning : 'std');
  const [bTuning, setBTuning] = useState(init?.part === 'bass' && init?.tuning ? init.tuning : 'bass');
  const [channel, setChannel] = useState<ChannelMode>(init?.channel ?? 'mix');
  const [title, setTitle] = useState(init?.title ?? '');
  const [status, setStatus] = useState<'idle' | 'decoding' | 'ready' | 'analysing'>(init?.buf ? 'ready' : 'idle');
  const [prog, setProg] = useState({ stage: '', frac: 0 });
  const [err, setErr] = useState('');
  const [over, setOver] = useState(false);
  const [previewing, setPreviewing] = useState(false);
  const preview = useRef<MediaPlayer | null>(null);
  const handed = useRef(false);
  const alive = useRef(true);
  const inputRef = useRef<HTMLInputElement>(null);

  // unmount only: a cleanup keyed on url would run on every new file and silence the analysis
  const urlRef = useRef(url);
  urlRef.current = url;
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      preview.current?.dispose();
      const u = urlRef.current;
      if (u && !handed.current && u !== init?.url) URL.revokeObjectURL(u);
    };
  }, []);

  const chosen = PARTS.filter(p => parts.has(p.v));
  const toggle = (p: Part) => setParts(s => { const n = new Set(s); if (n.has(p)) { if (n.size > 1) n.delete(p); } else n.add(p); return n; });

  const dur = buf?.duration ?? 0;
  const pick = async (f: File) => {
    setErr('');
    if (f.size > MAX_FILE_MB * 1048576) { setErr(`That file is ${Math.round(f.size / 1048576)} MB; the limit is ${MAX_FILE_MB} MB.`); return; }
    if (!/^(audio|video)\//.test(f.type) && !AUDIO_EXT.test(f.name)) { setErr('Choose an audio or video file (MP3, WAV, M4A, FLAC, MP4 and similar).'); return; }
    preview.current?.dispose(); preview.current = null; setPreviewing(false);
    setStatus('decoding');
    try {
      const bb = await decodeFile(f);
      if (!alive.current) return;
      if (url && url !== init?.url) URL.revokeObjectURL(url);
      setFile(f); setBuf(bb); setUrl(URL.createObjectURL(f)); setPk(peaks(bb, 240));
      setA(0); setB(Math.min(bb.duration, MAX_REGION_S));
      setTitle(f.name.replace(/\.[^.]+$/, '').replace(/[_]+/g, ' ').slice(0, 80));
      setStatus('ready');
    } catch {
      if (!alive.current) return;
      setStatus(buf ? 'ready' : 'idle');
      setErr('This browser could not read the audio in that file. Try an MP3, WAV, M4A or MP4.');
    }
  };
  const setRegion = (x: number, y: number) => {
    let s = Math.max(0, Math.min(x, dur - 1)), e = Math.max(s + 1, Math.min(y, dur));
    if (e - s > MAX_REGION_S) { if (x !== a) e = s + MAX_REGION_S; else s = e - MAX_REGION_S; }
    setA(Math.round(s * 10) / 10); setB(Math.round(e * 10) / 10);
  };
  const togglePreview = () => {
    if (!url) return;
    if (previewing) { preview.current?.stop(); setPreviewing(false); return; }
    if (!preview.current) preview.current = new MediaPlayer(url, 0, (_t, on) => { if (!on) setPreviewing(false); });
    preview.current.click = false;
    preview.current.play({ from: a, to: b, speed: 1, loop: false, countIn: 0, clicks: [], accents: new Set() });
    setPreviewing(true);
  };
  const go = async () => {
    if (!buf || !file || !url) return;
    preview.current?.stop(); setPreviewing(false);
    setStatus('analysing'); setErr(''); setProg({ stage: 'Preparing the audio', frac: 0 });
    try {
      const x = await analysisSignal(buf, channel, a, b);
      const fp = fingerprint(x, ANALYSIS_SR);
      const name = title.trim().slice(0, 120) || 'Untitled track';
      const group = init?.group ?? newId();
      // the parts are decoded side by side, as many at once as the device has cores to spare
      const lanes = Math.max(1, Math.min(chosen.length, (navigator.hardwareConcurrency || 2) - 1));
      const fracs = chosen.map(() => 0);
      const show = () => {
        if (!alive.current) return;
        const total = fracs.reduce((a, v) => a + v, 0) / chosen.length;
        const stage = chosen.length > 1 ? `Decoding ${chosen.map((p, i) => `${p.label} ${Math.round(fracs[i] * 100)}%`).join(' · ')}` : last;
        setProg({ stage, frac: total });
      };
      let last = '';
      const one = async (i: number): Promise<SongDoc> => {
        const p = chosen[i];
        const id = newId();
        const tuning = p.v === 'bass' ? bTuning : gTuning;
        const settings: Settings = { part: p.v, instrument: p.v === 'bass' ? 'bass' : 'guitar', tuning, channel, start: a, end: b };
        // the worker takes ownership of the samples it gets, so each part gets its own copy
        const tr = await analyse(x.slice(), settings, name, id, (stage, frac) => { fracs[i] = frac; last = stage; show(); });
        fracs[i] = 1; show();
        return { v: 1, id, title: name, created: Date.now(), updated: Date.now(), part: p.v, tr, ov: {}, progress: { cards: {}, log: {} }, fp, group };
      };
      const docs: SongDoc[] = new Array(chosen.length);
      let next = 0;
      await Promise.all(Array.from({ length: lanes }, async () => {
        while (next < chosen.length) { const i = next++; docs[i] = await one(i); }
      })).catch(e => { cancel(); throw e; });
      if (!alive.current) return;
      handed.current = true;
      onDone(docs, { url, offset: a, file, buf });
    } catch (e) {
      if (!alive.current) return;
      setStatus('ready');
      const m = e instanceof Error ? e.message : String(e);
      if (m !== 'cancelled') setErr(m);
    }
  };
  const gTunings = TUNINGS.filter(t => !t.id.startsWith('bass'));
  const bTunings = TUNINGS.filter(t => t.id.startsWith('bass'));
  const hasGuitar = parts.has('lead') || parts.has('rhythm');
  const busy = status === 'analysing' || status === 'decoding';

  return (
    <form class="new" onSubmit={e => { e.preventDefault(); go(); }}>
      <ol class="new-steps">
        <li>
          <h3>The track</h3>
          <div class={`drop${over ? ' over' : ''}`}
            onDragOver={e => { e.preventDefault(); setOver(true); }} onDragLeave={() => setOver(false)}
            onDrop={e => { e.preventDefault(); setOver(false); const f = e.dataTransfer?.files?.[0]; if (f && !busy) pick(f); }}>
            <input ref={inputRef} id="nw-file" type="file" accept="audio/*,video/*" class="visually-hidden" disabled={busy}
              onChange={e => { const f = (e.currentTarget as HTMLInputElement).files?.[0]; if (f) pick(f); (e.currentTarget as HTMLInputElement).value = ''; }} />
            <label for="nw-file" class="secondary filebtn">{file ? 'Choose another file' : 'Choose a file'}</label>
            <span class="fine">{status === 'decoding' ? 'Reading the audio…' : file ? `${file.name} · ${fmtTime(dur)}` : 'or drop an audio or video file here. It stays on this device.'}</span>
          </div>
        </li>
        <li>
          <h3>Parts to decode</h3>
          <p class="fine">All three are decoded by default, so you can switch between them at the top of the page. Untick the ones you do not need.</p>
          <div class="parts" role="group" aria-label="Parts to decode">
            {PARTS.map(p => (
              <button type="button" role="checkbox" aria-checked={parts.has(p.v)} key={p.v} class={`part${parts.has(p.v) ? ' on' : ''}`} onClick={() => toggle(p.v)} disabled={status === 'analysing' || (parts.has(p.v) && parts.size === 1)}>
                <span class="part-name"><span class="tick" aria-hidden="true">{parts.has(p.v) ? '✓' : ''}</span>{p.label}</span>
                <span class="part-about">{p.about}</span>
              </button>
            ))}
          </div>
        </li>
        {buf && (
          <li>
            <h3>Which section</h3>
            <Waveform peaks={pk} dur={dur} a={a} b={b} onChange={setRegion} />
            <div class="region">
              <label for="nw-a">From <b>{fmtTime(a)}</b></label>
              <input id="nw-a" type="range" min="0" max={Math.max(1, dur)} step="0.1" value={a} onInput={e => setRegion(Number((e.currentTarget as HTMLInputElement).value), b)} disabled={status === 'analysing'} />
              <label for="nw-b">To <b>{fmtTime(b)}</b></label>
              <input id="nw-b" type="range" min="0" max={Math.max(1, dur)} step="0.1" value={b} onInput={e => setRegion(a, Number((e.currentTarget as HTMLInputElement).value))} disabled={status === 'analysing'} />
            </div>
            <div class="btn-row">
              <button type="button" class="secondary" onClick={togglePreview} disabled={status === 'analysing'}>{previewing ? 'Stop' : 'Listen to this section'}</button>
              <span class="fine">{fmtTime(b - a)} selected{dur > MAX_REGION_S ? ` (up to ${MAX_REGION_S / 60} minutes)` : ''}</span>
            </div>
            <p class="fine">{parts.has('lead') ? 'Shorter sections give cleaner lessons: one solo or one riff at a time.' : 'Choose a verse or chorus without a guitar solo on top: the chords come through much more clearly.'}</p>
          </li>
        )}
        {buf && (
          <li>
            <h3>Details</h3>
            <div class="form-grid">
              <label for="nw-title">Title</label>
              <input id="nw-title" type="text" maxLength={120} value={title} onInput={e => setTitle((e.currentTarget as HTMLInputElement).value)} autoComplete="off" />
              {hasGuitar && <label for="nw-tuning">Guitar tuning</label>}
              {hasGuitar && (
                <select id="nw-tuning" value={gTuning} onChange={e => setGTuning((e.currentTarget as HTMLSelectElement).value)}>
                  {gTunings.map(t => <option key={t.id} value={t.id}>{t.name}</option>)}
                </select>
              )}
              {parts.has('bass') && <label for="nw-btuning">Bass tuning</label>}
              {parts.has('bass') && (
                <select id="nw-btuning" value={bTuning} onChange={e => setBTuning((e.currentTarget as HTMLSelectElement).value)}>
                  {bTunings.map(t => <option key={t.id} value={t.id}>{t.name}</option>)}
                </select>
              )}
              <label for="nw-ch">Listen to</label>
              <select id="nw-ch" value={channel} onChange={e => setChannel((e.currentTarget as HTMLSelectElement).value as ChannelMode)}>
                <option value="mix">The whole mix</option>
                <option value="left">Left channel (if the part is panned left)</option>
                <option value="right">Right channel (if the part is panned right)</option>
                <option value="side">Sides only (removes what is centred, often vocals and bass)</option>
              </select>
            </div>
          </li>
        )}
      </ol>
      {err && <p class="warn" role="alert">{err}</p>}
      {status === 'analysing' ? (
        <div class="progress" role="status" aria-live="polite">
          <div class="prog-label">{prog.stage || 'Working'}… {Math.round(prog.frac * 100)}%</div>
          <div class="prog-track"><div class="prog-fill" style={{ width: `${Math.round(prog.frac * 100)}%` }} /></div>
          <button type="button" class="ghost" onClick={() => { cancel(); setStatus('ready'); }}>Cancel</button>
        </div>
      ) : (
        <div class="btn-row end">
          <span class="fine">{storeNote}</span>
          <button type="submit" class="primary" disabled={!buf || status !== 'ready'}>{chosen.length === PARTS.length ? 'Decode all three parts' : `Decode the ${chosen.map(p => p.label.toLowerCase()).join(' and ')}`}</button>
        </div>
      )}
    </form>
  );
}

// ------------------------------------------------------------------ library

/** One entry per track: its parts together, newest first. */
export function groupTracks(docs: SongDoc[]): { d: SongDoc; all: SongDoc[] }[] {
  const out: { d: SongDoc; all: SongDoc[] }[] = [];
  for (const doc of docs) {
    const g = out.find(t => sameTrack(t.d, doc));
    if (g) g.all.push(doc); else out.push({ d: doc, all: [doc] });
  }
  return out;
}

export function Library({ docs, mode, currentId, onOpen, onRename, onDelete, onImport }: {
  docs: SongDoc[] | null; mode: string; currentId: string | null;
  onOpen: (d: SongDoc) => void; onRename: (d: SongDoc, title: string) => void; onDelete: (d: SongDoc) => void; onImport: (d: SongDoc) => void;
}) {
  const [renaming, setRenaming] = useState<string | null>(null);
  const [name, setName] = useState('');
  const [confirm, setConfirm] = useState<string | null>(null);
  const [err, setErr] = useState('');
  const importFile = async (f: File) => {
    setErr('');
    if (f.size > 8 * 1048576) { setErr('That file is too large to be a saved analysis.'); return; }
    try { onImport(cleanSong(JSON.parse(await f.text()))); }
    catch (e) { setErr(e instanceof SyntaxError ? 'That file is not valid JSON.' : e instanceof Error ? e.message : 'Could not import that file.'); }
  };
  const where = mode === 'db' ? 'Saved privately to your account: only you can see these.' : mode === 'local' ? 'Saved in this browser only. Export a song to keep a copy.' : mode === 'loading' ? 'Looking for your saved songs…' : 'Saving is not available here. Export each analysis to keep it.';
  return (
    <div class="library">
      <p class="fine">{where}</p>
      {docs === null ? <p>Loading…</p> : docs.length === 0 ? (
        <div class="empty">
          <h3>No saved analyses yet</h3>
          <p>Analyse a track and it appears here with its corrections and practice history.</p>
        </div>
      ) : (
        <ul class="lib-list">
          {groupTracks(docs).map(({ d, all }) => (
            <li key={d.id} class={all.some(x => x.id === currentId) ? 'current' : ''}>
              {renaming === d.id ? (
                <form class="inline" onSubmit={e => { e.preventDefault(); if (name.trim()) all.forEach(x => onRename(x, name.trim().slice(0, 120))); setRenaming(null); }}>
                  <label class="visually-hidden" for={`rn-${d.id}`}>New title</label>
                  <input id={`rn-${d.id}`} type="text" value={name} maxLength={120} onInput={e => setName((e.currentTarget as HTMLInputElement).value)} />
                  <button type="submit" class="primary small">Save</button>
                  <button type="button" class="ghost small" onClick={() => setRenaming(null)}>Cancel</button>
                </form>
              ) : (
                <>
                  <div class="lib-open-wrap">
                    <button type="button" class="lib-open" onClick={() => onOpen(d)}>
                      <span class="lib-title">{d.title}</span>
                      <span class="sub">{fmtTime(d.tr.duration)} · {new Date(d.updated).toLocaleDateString()}</span>
                    </button>
                    <span class="lib-parts" aria-label="Decoded parts">
                      {PARTS.filter(p => all.some(x => x.part === p.v)).map(p => (
                        <button type="button" key={p.v} class="chip btn small" onClick={() => onOpen(all.find(x => x.part === p.v)!)}>{p.label}</button>
                      ))}
                    </span>
                  </div>
                  {confirm === d.id ? (
                    <span class="lib-actions">
                      <span class="fine">{all.length > 1 ? `Delete all ${all.length} parts with their practice history?` : 'Delete with its practice history?'}</span>
                      <button type="button" class="danger small" onClick={() => { setConfirm(null); all.forEach(onDelete); }}>Delete</button>
                      <button type="button" class="ghost small" onClick={() => setConfirm(null)}>Keep</button>
                    </span>
                  ) : (
                    <span class="lib-actions">
                      <button type="button" class="ghost small" onClick={() => { setRenaming(d.id); setName(d.title); }}>Rename</button>
                      <button type="button" class="ghost small" onClick={() => setConfirm(d.id)}>Delete</button>
                    </span>
                  )}
                </>
              )}
            </li>
          ))}
        </ul>
      )}
      <div class="btn-row">
        <input id="lib-import" type="file" accept=".json,application/json" class="visually-hidden" onChange={e => { const f = (e.currentTarget as HTMLInputElement).files?.[0]; if (f) importFile(f); (e.currentTarget as HTMLInputElement).value = ''; }} />
        <label for="lib-import" class="secondary filebtn">Import an analysis (.json)</label>
      </div>
      {err && <p class="warn" role="alert">{err}</p>}
    </div>
  );
}

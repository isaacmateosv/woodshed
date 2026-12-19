// Woodshed: the app shell. Holds the open song, derives its lesson, runs playback and practice,
// and saves privately. The engine runs in a Web Worker; audio never leaves the device.

import { render } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import type { BeatGrid, Lesson, Note, Overrides, Part, Settings, Transcription } from '../engine/types.ts';
import { buildLesson } from '../engine/lesson.ts';
import { buildChordLesson, type ChordLesson } from '../engine/chordlesson.ts';
import { beatPosition } from '../engine/rhythm.ts';
import { tonicName } from '../engine/theory.ts';
import type { StrumEvent } from '../engine/strumsynth.ts';
import { BufferPlayer, MediaPlayer, analysisSignal, audioCtx, decodeFile, wavBlob, cleanMix, ANALYSIS_SR, DEFAULT_MIX, type Mix, type PlayRequest } from './audio.ts';
import { MixPanel, mixSummary } from './ui/mix.tsx';
import { toggleNeckView } from './ui/neck3d.tsx';
import { EXAMPLE_TITLES, exampleTranscription } from './examples.ts';
import { SongStore, fingerprint, newCard, newId, rate, sameTrack, today, type Progress, type SongDoc } from './store.ts';
import { hot } from './platform.ts';
import type { WorkerJob } from './worker.ts';
import { Seg, Sheet, fmtTime, posBus, usePos } from './ui/common.tsx';
import { GrooveCard, LeadOverview, NoteFix, PhraseDetail, PhraseStrip, type LabelMode } from './ui/lead.tsx';
import { ChordFix, RhythmLearn, type Region } from './ui/rhythm.tsx';
import { Shortcuts, Stage } from './ui/stage.tsx';
import { ExportView, FixSettings, PracticeView, type LoopTarget } from './ui/practice.tsx';
import { Library, NewAnalysis, PARTS, groupTracks, type AudioSrc, type NewInit } from './ui/sheets.tsx';

const MIX_KEY = 'woodshed.mix.v1';
const loadMix = (): Mix => { try { return cleanMix(JSON.parse(localStorage.getItem(MIX_KEY) || 'null')); } catch { return DEFAULT_MIX; } };
const SYNTH_SR = 32000; // the cabinet rolls off at 5 kHz, so 32 kHz loses nothing you can hear

// ------------------------------------------------------------------ the engine worker(s)

class Engine {
  private url: Promise<string> | null = null;
  private rw: Promise<Worker> | null = null;
  private rid = 0;
  private wait = new Map<number, { res: (x: Float32Array) => void; rej: (e: Error) => void }>();
  // the worker is one of the page's own files, fetched once and started from a blob: URL
  private async make(): Promise<Worker> {
    this.url ??= fetch('worker.js').then(r => { if (!r.ok) throw new Error(String(r.status)); return r.text(); })
      .then(src => URL.createObjectURL(new Blob([src], { type: 'text/javascript' })))
      .catch(() => { this.url = null; throw new Error('The audio engine could not be loaded. Reload the page to try again.'); });
    return new Worker(await this.url);
  }
  private renderer(): Promise<Worker> {
    this.rw ??= this.make().then(w => {
      w.onmessage = (e: MessageEvent) => {
        const m = e.data, p = this.wait.get(m.rid);
        if (!p) return;
        this.wait.delete(m.rid);
        if (m.type === 'rendered') p.res(m.samples); else p.rej(new Error(m.message || 'Rendering failed.'));
      };
      w.onerror = e => {
        e.preventDefault();
        this.wait.forEach(p => p.rej(new Error('The audio engine stopped.')));
        this.wait.clear(); w.terminate(); this.rw = null;
      };
      return w;
    }).catch(e => { this.rw = null; throw e; });
    return this.rw;
  }
  job(msg: DistributiveOmit<Exclude<WorkerJob, { type: 'analyse' }>, 'rid'>): Promise<Float32Array> {
    const rid = ++this.rid;
    return new Promise((res, rej) => {
      this.wait.set(rid, { res, rej });
      this.renderer().then(w => w.postMessage({ ...msg, rid })).catch(e => { this.wait.delete(rid); rej(e); });
    });
  }
  // one worker per analysis, so the parts of a track are decoded side by side
  private aborts = new Set<(e: Error) => void>();
  analyse = async (samples: Float32Array, settings: Settings, title: string, id: string, onProgress: (s: string, f: number) => void): Promise<Transcription> => {
    let stopped = false;
    const early = () => { stopped = true; };
    this.aborts.add(early);
    const w = await this.make().finally(() => this.aborts.delete(early));
    if (stopped) { w.terminate(); throw new Error('cancelled'); }
    return new Promise((res, rej) => {
      const abort = (e: Error) => { done(); rej(e); };
      const done = () => { w.terminate(); this.aborts.delete(abort); };
      this.aborts.add(abort);
      w.onmessage = (e: MessageEvent) => {
        const m = e.data;
        if (m.type === 'progress') onProgress(m.stage, m.frac);
        else if (m.type === 'done') { done(); res(m.tr); }
        else if (m.type === 'error') { done(); rej(new Error(m.message)); }
      };
      w.onerror = e => { e.preventDefault(); done(); rej(new Error('The analysis stopped unexpectedly. Try a shorter section.')); };
      w.postMessage({ type: 'analyse', samples, settings, title, id }, [samples.buffer]);
    });
  };
  cancel = () => { [...this.aborts].forEach(a => a(new Error('cancelled'))); this.aborts.clear(); };
}
type DistributiveOmit<T, K extends PropertyKey> = T extends unknown ? Omit<T, K> : never;

const store = new SongStore();
const engine = new Engine();
const exampleAudio = new Map<Part, AudioSrc>();

// ------------------------------------------------------------------ state helpers

type Tab = 'learn' | 'practice' | 'fix' | 'export';
interface TP { speed: number; src: 'rec' | 'synth'; loop: boolean; countIn: boolean; click: boolean }
interface Open { doc: SongDoc; example: boolean; audio: AudioSrc | null }
interface Snap { songId?: string; exPart?: Part; tab?: Tab; sel?: number; chunk?: number | null; barSel?: [number, number] | null; tp?: TP }

const PART_LABEL: Record<Part, string> = { lead: 'Solo / lead guitar', rhythm: 'Rhythm guitar', bass: 'Bass' };
const TABS: { v: Tab; label: string }[] = [{ v: 'learn', label: 'Learn' }, { v: 'practice', label: 'Practice' }, { v: 'fix', label: 'Fix' }, { v: 'export', label: 'Export' }];

function exampleDoc(part: Part, progress?: Progress): SongDoc {
  return { v: 1, id: 'example-' + part, title: EXAMPLE_TITLES[part], created: 0, updated: 0, part, tr: exampleTranscription(part), ov: {}, progress: progress ?? { cards: {}, log: {} } };
}

function cleanSnap(d: unknown): Snap {
  if (!d || typeof d !== 'object') return {};
  const r = d as Record<string, unknown>, s: Snap = {};
  if (typeof r.songId === 'string' && /^[\w-]{1,40}$/.test(r.songId)) s.songId = r.songId;
  if (r.exPart === 'lead' || r.exPart === 'rhythm' || r.exPart === 'bass') s.exPart = r.exPart;
  if (typeof r.tab === 'string' && TABS.some(t => t.v === r.tab)) s.tab = r.tab as Tab;
  if (typeof r.sel === 'number' && r.sel >= 0 && r.sel < 5000) s.sel = Math.floor(r.sel);
  if (typeof r.chunk === 'number' && r.chunk >= 0 && r.chunk < 100) s.chunk = Math.floor(r.chunk);
  if (Array.isArray(r.barSel) && r.barSel.length === 2 && r.barSel.every(x => typeof x === 'number' && x >= 0)) s.barSel = [r.barSel[0], r.barSel[1]];
  const tp = r.tp as Record<string, unknown> | undefined;
  if (tp && typeof tp.speed === 'number') s.tp = { speed: Math.max(0.4, Math.min(1, tp.speed)), src: tp.src === 'synth' ? 'synth' : 'rec', loop: tp.loop !== false, countIn: tp.countIn !== false, click: tp.click === true };
  return s;
}

/** Strum directions from the beat grid: down on the beat and the "e"/"&" downs, up in between. */
function strumEvents(tr: Transcription, grid: BeatGrid): StrumEvent[] {
  const st = tr.strums ?? [];
  if (st.length) return st.map(s => ({ t: s.t, dir: Math.round(beatPosition(s.t, grid.beats) * 2) % 2 === 0 ? 'D' : 'U', acc: s.a }));
  return grid.beats.map(t => ({ t, dir: 'D' as const, acc: 0.6 }));
}

function buildRequest(r: Region, grid: BeatGrid, tp: TP): PlayRequest {
  const beats = grid.beats, bpb = grid.beatsPerBar || 4, period = 60 / Math.max(20, grid.bpm);
  const beatAt = (k: number) => (!beats.length ? k * period : k < 0 ? beats[0] + k * period : k >= beats.length ? beats[beats.length - 1] + (k - beats.length + 1) * period : beats[k]);
  let bi = beats.length && beats[0] > r.from + 0.02 ? Math.floor((r.from - beats[0]) / period) : 0;
  while (bi + 1 < beats.length && beats[bi + 1] <= r.from + 0.02) bi++;
  const isDown = (k: number) => ((((k - grid.downbeat) % bpb) + bpb) % bpb) === 0;
  let from = r.from;
  const clicks: number[] = [], accents = new Set<number>();
  let countIn = 0;
  if (tp.countIn) {
    const aligned = beatAt(bi);
    if (aligned >= 0 && r.from - aligned < period * 1.01) from = aligned;
    for (let k = bpb; k >= 1; k--) { clicks.push(from - k * period); if (k === bpb) accents.add(clicks.length - 1); }
    countIn = bpb * period;
  }
  if (tp.click) {
    for (let k = bi; beatAt(k) <= r.to + 1e-3 && clicks.length < 4000; k++) {
      const t = beatAt(k);
      if (t < from - 1e-3) continue;
      clicks.push(t);
      if (isDown(k)) accents.add(clicks.length - 1);
    }
  }
  return { from, to: r.to, speed: tp.speed, loop: tp.loop, countIn, clicks, accents };
}

// ------------------------------------------------------------------ where you left off, per song

interface Place { tab?: Tab; sel?: number; barSel?: [number, number] | null; speed?: number; at: number }
const PLACE_KEY = 'woodshed.place.v1';
function readPlaces(): Record<string, Place> {
  try { const v = JSON.parse(localStorage.getItem(PLACE_KEY) || '{}'); return v && typeof v === 'object' ? v : {}; } catch { return {}; }
}
function placeOf(id: string): Place | undefined {
  const r = readPlaces()[id] as unknown as Record<string, unknown> | undefined;
  if (!r || typeof r !== 'object') return undefined;
  const tab = TABS.find(t => t.v === r.tab)?.v;
  const sel = typeof r.sel === 'number' && Number.isInteger(r.sel) && r.sel >= 0 && r.sel < 500 ? r.sel : undefined;
  const bs = Array.isArray(r.barSel) && r.barSel.length === 2 && r.barSel.every((v: unknown) => Number.isInteger(v) && (v as number) >= 0 && (v as number) < 5000) ? r.barSel as [number, number] : null;
  const speed = typeof r.speed === 'number' && r.speed >= 0.4 && r.speed <= 1 ? r.speed : undefined;
  return { tab, sel, barSel: bs, speed, at: Number(r.at) || 0 };
}
function savePlace(id: string, p: Place) {
  try {
    const all = readPlaces();
    all[id] = p;
    // keep the 200 most recent songs
    const keys = Object.keys(all).sort((a, b) => (all[b]?.at ?? 0) - (all[a]?.at ?? 0));
    for (const k of keys.slice(200)) delete all[k];
    localStorage.setItem(PLACE_KEY, JSON.stringify(all));
  } catch { /* storage full or blocked: not worth bothering the player */ }
}

// ------------------------------------------------------------------ the app

function App({ boot }: { boot: Snap }) {
  const [open, setOpen] = useState<Open>(() => ({ doc: exampleDoc(boot.exPart ?? 'lead'), example: true, audio: exampleAudio.get(boot.exPart ?? 'lead') ?? null }));
  const exProgress = useRef<Partial<Record<Part, Progress>>>({});
  const [library, setLibrary] = useState<SongDoc[] | null>(null);
  const [storeMode, setStoreMode] = useState<string>(store.mode);
  const [tab, setTab] = useState<Tab>(boot.tab ?? 'learn');
  const [sel, setSel] = useState(boot.sel ?? 0);
  const [chunk, setChunk] = useState<number | null>(boot.chunk ?? null);
  const [barSel, setBarSel] = useState<[number, number] | null>(boot.barSel ?? null);
  const [custom, setCustom] = useState<Region | null>(null);
  const [whole, setWhole] = useState(false);
  const [mode, setMode] = useState<LabelMode>((boot.exPart ?? 'lead') === 'bass' ? 'role' : 'deg');
  const [numerals, setNumerals] = useState(false);
  const [tp, setTp] = useState<TP>(boot.tp ?? { speed: 0.75, src: 'rec', loop: true, countIn: true, click: false });
  const [playing, setPlaying] = useState(false);
  const [busy, setBusy] = useState('');
  const [sheet, setSheet] = useState<null | 'new' | 'library' | 'keys' | 'mix'>(null);
  const [mix, setMix] = useState<Mix>(loadMix);
  const [stage, setStage] = useState(false);
  const [newInit, setNewInit] = useState<NewInit | null>(null);
  const [toast, setToast] = useState('');
  const [hist, setHist] = useState<{ tr: Transcription; ov: Overrides }[]>([]);
  const touched = useRef(false);
  const toastTimer = useRef(0);
  const showToast = (m: string) => { setToast(m); clearTimeout(toastTimer.current); toastTimer.current = window.setTimeout(() => setToast(''), 5000); };

  const part = open.doc.part;

  // ---- the lesson, derived (pure, cheap) ----
  const view = useMemo(() => {
    const tr = structuredClone(open.doc.tr) as Transcription;
    let L: Lesson | null = null, err = '';
    if (part !== 'rhythm') { try { L = tr.notes.length ? buildLesson(tr, open.doc.ov) : null; } catch (e) { err = e instanceof Error ? e.message : String(e); } }
    return { tr, L, err };
  }, [open.doc.tr, open.doc.ov, part]);
  const CL = useMemo<ChordLesson | null>(() => {
    if (!open.doc.tr.chords?.length) return null;
    try { return buildChordLesson(open.doc.tr, open.doc.ov); } catch { return null; }
  }, [open.doc.tr, open.doc.ov]);
  const L = view.L;
  const grid = L?.grid ?? CL?.grid ?? open.doc.tr.grid;
  const nPhr = L?.phrases.length ?? 0;
  const selP = Math.min(sel, Math.max(0, nPhr - 1));

  // ---- what plays ----
  const regionOf = (s: { sel: number; chunk: number | null; barSel: [number, number] | null; custom: Region | null; whole: boolean }): Region => {
    const tr = view.tr, dur = tr.duration;
    const all = { from: 0, to: dur, label: 'Whole track' };
    if (s.custom) return s.custom;
    if (s.whole) return part !== 'rhythm' && L?.phrases.length ? { ...all, label: `Whole track · phrase ${Math.min(s.sel, L.phrases.length - 1) + 1}` } : all;
    if (part !== 'rhythm' && L) {
      const ph = L.phrases[Math.min(s.sel, L.phrases.length - 1)];
      if (!ph) return all;
      const ch = s.chunk !== null ? ph.chunks[s.chunk] : undefined;
      const idx = ch ? ph.noteIdx.slice(ch.from, ch.to) : ph.noteIdx;
      const ns = idx.map(i => tr.notes[i]);
      if (!ns.length) return all;
      return { from: Math.max(0, ns[0].t - 0.12), to: Math.min(dur, Math.max(...ns.map(n => n.t + n.d)) + 0.3), label: `Phrase ${L.phrases.indexOf(ph) + 1}${ch ? ` · notes ${ch.from + 1}–${ch.to}` : ''}` };
    }
    if (CL && s.barSel) {
      const a = CL.bars[s.barSel[0]], b = CL.bars[s.barSel[1]];
      if (a && b) return { from: a.t0, to: b.t1, label: s.barSel[0] === s.barSel[1] ? `Bar ${s.barSel[0] + 1}` : `Bars ${s.barSel[0] + 1}–${s.barSel[1] + 1}` };
    }
    return all;
  };
  const region = regionOf({ sel: selP, chunk, barSel, custom, whole });

  // ---- players ----
  const media = useRef<MediaPlayer | null>(null);
  const synth = useRef<BufferPlayer | null>(null);
  const tick = useRef<(t: number, on: boolean) => void>(() => {});
  const practice = useRef({ last: 0, acc: 0 });
  const synthCache = useRef<{ key: string; samples: Float32Array } | null>(null);
  const guideCache = useRef<{ key: string; samples: Float32Array } | null>(null);
  const liveReq = useRef<{ id: number; req: PlayRequest } | null>(null);
  const playId = useRef(0);

  tick.current = (t, on) => {
    if (!on) { setPlaying(false); posBus.set(null); flushMinutes(); return; }
    posBus.set(t);
    const now = performance.now(), p = practice.current;
    if (p.last) p.acc += Math.min(0.5, (now - p.last) / 1000);
    p.last = now;
    if (p.acc >= 30) flushMinutes();
  };
  useEffect(() => { synth.current = new BufferPlayer((t, on) => tick.current(t, on)); return () => synth.current?.stop(); }, []);
  useEffect(() => {
    media.current?.dispose();
    media.current = open.audio ? new MediaPlayer(open.audio.url, open.audio.offset, (t, on) => tick.current(t, on)) : null;
    media.current?.setMix(mix, part);
  }, [open.audio?.url, open.audio?.offset]);
  useEffect(() => {
    media.current?.setMix(mix, part);
    try { localStorage.setItem(MIX_KEY, JSON.stringify(mix)); } catch { /* storage full or off */ }
  }, [mix, part]);
  // the guide is rendered only while it is audible; turning it up mid-play brings it in at once
  const attachGuide = (id: number, req: PlayRequest) => {
    const m = media.current;
    if (!m) return;
    if (mix.guide <= 0) { m.setGuide(null, SYNTH_SR); return; }
    renderSynth(req, true).then(samples => { if (id === playId.current && media.current === m) m.setGuide(samples, SYNTH_SR); }).catch(() => {});
  };
  const guideOn = mix.guide > 0;
  useEffect(() => { const L = liveReq.current; if (L && L.id === playId.current && playing) attachGuide(L.id, L.req); }, [guideOn]);

  const stopAll = () => { playId.current++; media.current?.stop(); synth.current?.stop(); setPlaying(false); setBusy(''); posBus.set(null); practice.current.last = 0; };

  const startPlayback = async (r: Region, t: TP) => {
    touched.current = true;
    const id = ++playId.current;
    media.current?.stop(); synth.current?.stop();
    audioCtx().resume().catch(() => {});
    const req = buildRequest(r, grid, t);
    if (t.src === 'rec' && media.current) {
      media.current.click = t.click;
      media.current.setMix(mix, part);
      media.current.play(req);
      liveReq.current = { id, req };
      attachGuide(id, req);
      setPlaying(true);
      return;
    }
    setBusy('Preparing the synth…');
    setPlaying(true);
    try {
      const samples = await renderSynth(req);
      if (id !== playId.current) return;
      setBusy('');
      await synth.current!.play(req, samples, SYNTH_SR);
    } catch (e) {
      if (id !== playId.current) return;
      setBusy(''); setPlaying(false);
      showToast(e instanceof Error ? e.message : 'Playback failed.');
    }
  };
  /** The synth's take on the part. As a guide under the recording it has no count-in and no clicks. */
  const renderSynth = async (req: PlayRequest, guide = false): Promise<Float32Array> => {
    const tr = view.tr, cache = guide ? guideCache : synthCache;
    const key = JSON.stringify([open.doc.id, open.doc.updated, open.doc.tr.notes.length, open.doc.ov, req.from, req.to, req.speed, guide ? 0 : req.countIn, guide ? 0 : req.clicks.length, part]);
    if (cache.current?.key === key) return cache.current.samples;
    const accent = guide ? [] : [...req.accents];
    const base = { sr: SYNTH_SR, from: req.from, to: req.to, speed: req.speed, countIn: guide ? 0 : req.countIn, clicks: guide ? [] : req.clicks, accent };
    const samples = part === 'rhythm'
      ? await engine.job({ type: 'render', kind: 'strums', chords: tr.chords ?? [], strums: strumEvents(tr, grid).filter(s => s.t > req.from - 0.5 && s.t < req.to), tuning: tr.settings.tuning.startsWith('bass') ? 'std' : tr.settings.tuning, opts: base })
      : await engine.job({ type: 'render', kind: 'notes', notes: tr.notes.filter(n => n.t + n.d > req.from - 0.5 && n.t < req.to + 0.05), opts: part === 'bass' ? { ...base, instrument: 'bass', drive: 0, sustainDb: 20 } : base });
    cache.current = { key, samples };
    return samples;
  };
  const play = () => { if (playing) stopAll(); else startPlayback(region, effTp()); };
  const effTp = (t: TP = tp): TP => (t.src === 'rec' && !media.current ? { ...t, src: 'synth' } : t);

  // restart when the selection or the settings change mid-play
  const rkey = `${region.from}|${region.to}|${tp.speed}|${tp.src}|${tp.loop}|${tp.click}`;
  const lastKey = useRef(rkey);
  useEffect(() => {
    if (lastKey.current === rkey) return;
    lastKey.current = rkey;
    if (playing && !busy) startPlayback(region, { ...effTp(), countIn: false });
  }, [rkey]);

  // ---- saving ----
  const saveTimer = useRef(0);
  const pending = useRef<SongDoc | null>(null);
  const flushSave = () => {
    const d = pending.current;
    pending.current = null;
    clearTimeout(saveTimer.current);
    if (!d || store.mode === 'none' || store.mode === 'loading') return;
    store.save(d).then(() => setLibrary(lib => {
      const rest = (lib ?? []).filter(x => x.id !== d.id);
      return [{ ...d, updated: Date.now() }, ...rest];
    })).catch(e => showToast(e instanceof Error ? e.message : 'Could not save.'));
  };
  const saveSoon = (d: SongDoc) => { pending.current = d; clearTimeout(saveTimer.current); saveTimer.current = window.setTimeout(flushSave, 800); };
  useEffect(() => {
    const h = () => { if (document.visibilityState === 'hidden') flushSave(); };
    document.addEventListener('visibilitychange', h);
    return () => document.removeEventListener('visibilitychange', h);
  }, []);

  const docRef = useRef(open);
  docRef.current = open;
  const updateDoc = (fn: (d: SongDoc) => SongDoc, history = false) => {
    const o = docRef.current;
    const d = fn(o.doc);
    if (history) setHist(h => [...h.slice(-29), { tr: o.doc.tr, ov: o.doc.ov }]);
    const next = { ...o, doc: { ...d, updated: Date.now() } };
    docRef.current = next;
    setOpen(next);
    if (o.example) exProgress.current[d.part] = d.progress; else saveSoon(next.doc);
  };
  const flushMinutes = () => {
    const p = practice.current;
    if (p.acc < 1) { p.last = 0; return; }
    const add = p.acc / 60;
    p.acc = 0; p.last = 0;
    const day = String(today());
    updateDoc(d => ({ ...d, progress: { ...d.progress, log: { ...d.progress.log, [day]: Math.round(((d.progress.log[day] ?? 0) + add) * 10) / 10 } } }));
  };

  // ---- opening songs ----
  const resetUi = (p: Part) => { setTab('learn'); setSel(0); setChunk(null); setBarSel(null); setCustom(null); setWhole(false); setHist([]); setMode(p === 'bass' ? 'role' : 'deg'); };
  const openDoc = (doc: SongDoc, audio: AudioSrc | null, keepUi = false) => {
    stopAll();
    flushSave();
    const o = docRef.current;
    if (o.audio && !o.example && o.audio.url !== audio?.url && !(audio === null && o.doc.fp && o.doc.fp === doc.fp)) URL.revokeObjectURL(o.audio.url);
    const keepAudio = audio ?? (o.audio && !o.example && o.doc.fp && o.doc.fp === doc.fp && o.doc.tr.settings.start === doc.tr.settings.start ? o.audio : null);
    const next = { doc, example: false, audio: keepAudio };
    docRef.current = next;
    setOpen(next);
    if (!keepUi) { resetUi(doc.part); restorePlace(doc); }
    synthCache.current = null;
  };
  const restorePlace = (doc: SongDoc, keepTab = false) => {
    const pl = placeOf(doc.id);
    if (!pl) return;
    if (pl.tab && !keepTab) setTab(pl.tab);
    if (pl.sel !== undefined) setSel(pl.sel);
    if (pl.barSel) setBarSel(pl.barSel);
    if (pl.speed) setTp(t => ({ ...t, speed: pl.speed! }));
    const where = doc.part === 'rhythm' ? (pl.barSel ? `bar ${pl.barSel[0] + 1}` : '') : pl.sel ? `phrase ${pl.sel + 1}` : '';
    if (where || pl.speed) showToast(`Picked up where you left off${where ? `: ${where}` : ''}${pl.speed ? ` at ${Math.round(pl.speed * 100)}%` : ''}.`);
  };
  const openExample = (p: Part) => {
    stopAll();
    flushSave();
    const next = { doc: exampleDoc(p, exProgress.current[p]), example: true, audio: exampleAudio.get(p) ?? null };
    docRef.current = next;
    setOpen(next);
    resetUi(p);
    synthCache.current = null;
  };

  // ---- the part switcher: the parts of this track decoded so far ----
  const siblings = useMemo(() => {
    const m: Partial<Record<Part, SongDoc>> = { [open.doc.part]: open.doc };
    // the built-in example has all three parts
    if (open.example) for (const p of PARTS) if (p.v !== open.doc.part) m[p.v] = exampleDoc(p.v, exProgress.current[p.v]);
    if (!open.example) for (const d of library ?? []) if (d.part !== open.doc.part && sameTrack(open.doc, d) && (!m[d.part] || m[d.part]!.updated < d.updated)) m[d.part] = d;
    return m;
  }, [open.doc, open.example, library]);
  const canDecode = !open.example && !!open.audio?.file && !!open.audio.buf;
  const switchTo = (doc: SongDoc) => {
    openDoc(doc, null, true);
    // keep the section (Learn, Practise...) and play-along mode; the selection belongs to the old part
    setSel(0); setChunk(null); setBarSel(null); setCustom(null); setHist([]); setMode(doc.part === 'bass' ? 'role' : 'deg');
    restorePlace(doc, true);
  };
  const decodePart = (p: Part) => {
    if (!canDecode) return;
    const s = open.doc.tr.settings;
    let group = open.doc.group;
    if (!group) {
      // older songs were saved one part at a time: tie this track's parts together from now on
      group = newId();
      const g = group;
      updateDoc(d => ({ ...d, group: g }));
      for (const d of Object.values(siblings)) if (d && d.id !== open.doc.id && !d.group) { const nd = { ...d, group: g }; store.save(nd).then(() => setLibrary(lib => (lib ?? []).map(x => (x.id === nd.id ? nd : x)))).catch(() => {}); }
    }
    const tuning = Object.values(siblings).find(d => d && (p === 'bass') === (d.part === 'bass'))?.tr.settings.tuning;
    setNewInit({ file: open.audio!.file!, buf: open.audio!.buf!, url: open.audio!.url, a: s.start, b: s.end || open.audio!.buf!.duration, channel: s.channel, title: open.doc.title, part: p, group, tuning });
    setSheet('new');
  };
  const goPart = (p: Part) => {
    touched.current = true;
    if (open.example) { const t = tab; openExample(p); setTab(t); return; }
    const d = siblings[p];
    if (d) switchTo(d);
    else if (canDecode) decodePart(p);
    else showToast(`The ${PART_LABEL[p].toLowerCase()} of this track has not been decoded yet. Attach the track to decode it.`);
  };

  // the example's "recording" is synthesised in the worker
  useEffect(() => {
    if (!open.example || open.audio) return;
    const p = open.doc.part;
    let live = true;
    engine.job({ type: 'example', part: p, sr: 22050 }).then(x => {
      const a = { url: URL.createObjectURL(wavBlob(x, 22050)), offset: 0 };
      exampleAudio.set(p, a);
      if (!live) return;
      const o = docRef.current;
      if (o.example && o.doc.part === p && !o.audio) { const next = { ...o, audio: a }; docRef.current = next; setOpen(next); }
    }).catch(() => {});
    return () => { live = false; };
  }, [open.example, open.doc.part, open.audio]);

  // the library: open the most recent song if the visitor has not started using the example
  useEffect(() => {
    let live = true;
    store.init().then(async () => {
      if (!live) return;
      setStoreMode(store.mode);
      if (store.mode === 'none') { setLibrary([]); return; }
      try {
        const list = await store.list();
        if (!live) return;
        setLibrary(list);
        const want = boot.songId ? list.find(d => d.id === boot.songId) : undefined;
        if (want) openDoc(want, null, true);
        else if (!touched.current && !boot.exPart && list.length) {
          // reopen the part practised last, not just the newest file
          const pl = (d: SongDoc) => placeOf(d.id)?.at ?? 0;
          const best = list.reduce((a, d) => (pl(d) > pl(a) ? d : a), list[0]);
          openDoc(best, null);
        }
      } catch {
        if (live) { setLibrary([]); showToast('Your saved songs could not be loaded right now.'); }
      }
    });
    return () => { live = false; };
  }, []);

  // ---- hot reload: keep the place ----
  const snap = useRef<Snap>({});
  snap.current = { songId: open.example ? undefined : open.doc.id, exPart: open.example ? part : undefined, tab, sel: selP, chunk, barSel, tp };
  useEffect(() => { hot()?.snapshot?.(() => snap.current); }, []);
  useEffect(() => {
    if (open.example || !touched.current) return;
    const id = open.doc.id;
    const t = window.setTimeout(() => savePlace(id, { tab, sel: selP, barSel, speed: tp.speed, at: Date.now() }), 400);
    return () => clearTimeout(t);
  }, [open.doc.id, open.example, tab, selP, barSel, tp.speed]);

  // ---- Markdown export of every phrase (the page shows one at a time) ----
  const exportRows = useRef<() => Record<string, string>[]>(() => []);
  exportRows.current = () => (L ? L.phrases.map((ph, i) => ({
    Phrase: `${i + 1}. ${ph.nickname} (${ph.name})`,
    Notes: ph.names.join(' '), Degrees: ph.degrees.join(' '),
    'Why it works': ph.insight.join(' '), 'Remember it': ph.mnemonics.map(m => `${m.label}: ${m.text}`).join(' '), Drills: ph.drills.join(' '),
  })) : []);
  useEffect(() => {
    const h = (e: Event) => { const d = (e as CustomEvent).detail; if (d?.setRows && exportRows.current().length) d.setRows('#phrases', exportRows.current()); };
    addEventListener('claude:export', h);
    return () => removeEventListener('claude:export', h);
  }, []);

  // ---- keyboard ----
  const keyRef = useRef<(e: KeyboardEvent) => void>(() => {});
  keyRef.current = e => {
    const tg = e.target as HTMLElement;
    if (sheet || e.metaKey || e.ctrlKey || e.altKey || /^(INPUT|SELECT|TEXTAREA)$/.test(tg.tagName) || tg.isContentEditable) return;
    const k = e.key;
    const act = (fn: () => void) => { e.preventDefault(); touched.current = true; fn(); };
    // these work even while a button has focus (right after clicking one)
    if (k === '1' || k === '2' || k === '3') { const p = PARTS[Number(k) - 1].v; if (p !== part) act(() => goPart(p)); return; }
    if (k === 'f' || k === 'F') return act(() => setStage(v => !v));
    if (k === 'Escape' && stage) return act(() => setStage(false));
    if (k === '?') return act(() => setSheet('keys'));
    if (k === '-' || k === '_' || k === '[') return act(() => bump(-0.05));
    if (k === '+' || k === '=' || k === ']') return act(() => bump(0.05));
    if (k === 'l' || k === 'L') return act(() => setTp(t => ({ ...t, loop: !t.loop })));
    if (k === 'w' || k === 'W') return act(() => setWholeMode(!whole));
    if (k === 's' || k === 'S') return act(() => setTp(t => ({ ...t, src: t.src === 'rec' ? 'synth' : 'rec' })));
    if (k === 'c' || k === 'C') return act(() => setTp(t => ({ ...t, countIn: !t.countIn })));
    if (k === 'm' || k === 'M') return act(() => setTp(t => ({ ...t, click: !t.click })));
    if (k === 'v' || k === 'V') return act(() => toggleNeckView());
    if (k === 'x' || k === 'X') return act(() => setSheet(v => (v === 'mix' ? null : 'mix')));
    if (k === 'PageDown' || k === 'PageUp') return act(() => step(k === 'PageDown' ? 1 : -1));
    // A button that was clicked keeps focus, but the player's hands are on the instrument now:
    // space and arrows drive playback. Reached with Tab, a button keeps its own keys.
    const kept = /^(BUTTON|SUMMARY)$/.test(tg.tagName) && !stage && (!byPointer.current || !!tg.closest('[role=tablist],[role=radiogroup],.seg'));
    if (kept) return;
    if (k === ' ') act(play);
    else if (k === 'ArrowRight' || k === 'ArrowLeft') act(() => step(k === 'ArrowRight' ? 1 : -1));
  };
  // one step through the phrases (or bars, for the rhythm part)
  const step = (d: number) => {
    if (part !== 'rhythm' && nPhr) pickPhrase(Math.max(0, Math.min(nPhr - 1, selP + d)));
    else if (CL?.bars.length) { const b = Math.max(0, Math.min(CL.bars.length - 1, (barSel?.[0] ?? -1) + d)); pickBars([b, b]); }
  };
  const bump = (d: number) => setTp(t => ({ ...t, speed: Math.max(0.4, Math.min(1, Math.round((t.speed + d) * 100) / 100)) }));
  const setWholeMode = (on: boolean) => { if (on) { setWhole(true); setCustom(null); setChunk(null); setTp(t => ({ ...t, loop: false })); } else { setWhole(false); setCustom(null); } };
  // was the last thing the player did a click or tap (rather than moving with Tab)?
  const byPointer = useRef(true);
  useEffect(() => {
    const h = (e: KeyboardEvent) => { if (e.key === 'Tab') byPointer.current = false; keyRef.current(e); };
    const p = () => { byPointer.current = true; };
    addEventListener('keydown', h); addEventListener('pointerdown', p, true);
    return () => { removeEventListener('keydown', h); removeEventListener('pointerdown', p, true); };
  }, []);

  // ---- selection ----
  const pickPhrase = (i: number) => { touched.current = true; setSel(i); setChunk(null); setCustom(null); setWhole(false); };
  const pickBars = (b: [number, number] | null) => { touched.current = true; setBarSel(b); setCustom(null); setWhole(false); };
  const loopTarget = (target: LoopTarget, speed: number) => {
    const t: TP = { ...tp, speed, loop: true };
    setTp(t);
    let r: Region;
    if (target.kind === 'phrase') { pickPhrase(target.i); r = regionOf({ sel: target.i, chunk: null, barSel: null, custom: null, whole: false }); }
    else if (target.kind === 'bars') { pickBars([target.a, target.b]); r = regionOf({ sel: selP, chunk: null, barSel: [target.a, target.b], custom: null, whole: false }); }
    else { setCustom(target.r); setWhole(false); r = target.r; }
    lastKey.current = `${r.from}|${r.to}|${t.speed}|${t.src}|${t.loop}|${t.click}`;
    startPlayback(r, effTp(t));
  };

  // ---- whole-track play-along: the lesson follows the phrase being played ----
  const followRef = useRef<(t: number | null) => void>(() => {});
  followRef.current = t => {
    if (t === null || !whole || part === 'rhythm' || !L || !L.phrases.length) return;
    let i = 0;
    for (let k = 0; k < L.phrases.length; k++) if (L.phrases[k].t0 - 0.6 <= t) i = k;
    if (i !== selP) { setSel(i); setChunk(null); }
  };
  useEffect(() => { const f = (t: number | null) => followRef.current(t); posBus.subs.add(f); return () => { posBus.subs.delete(f); }; }, []);

  // ---- edits ----
  const editNotes = (fn: (n: Note[]) => Note[]) => updateDoc(d => ({ ...d, tr: { ...d.tr, notes: fn(d.tr.notes) } }), true);
  const setOv = (ov: Overrides) => updateDoc(d => ({ ...d, ov }), true);
  const setTuning = (id: string) => updateDoc(d => ({ ...d, tr: { ...d.tr, settings: { ...d.tr.settings, tuning: id }, notes: d.tr.notes.map(n => (n.locked ? { ...n, locked: true, str: undefined, fret: undefined } : n)) } }), true);
  const undo = () => {
    const h = hist[hist.length - 1];
    if (!h) return;
    setHist(hist.slice(0, -1));
    updateDoc(d => ({ ...d, tr: h.tr, ov: h.ov }));
  };
  const onRate = (id: string, q: 1 | 2 | 3 | 4) => {
    let c = newCard();
    updateDoc(d => { c = rate(d.progress.cards[id] ?? newCard(), q); return { ...d, progress: { ...d.progress, cards: { ...d.progress.cards, [id]: c } } }; });
    setTp(t => ({ ...t, speed: c.spd ?? t.speed }));
    showToast(`${q === 1 ? 'Again' : q === 2 ? 'Hard' : q === 3 ? 'Good' : 'Easy'}: back ${c.ivl <= 0 ? 'later today' : c.ivl === 1 ? 'tomorrow' : `in ${c.ivl} days`}, next time at ${Math.round((c.spd ?? 0.7) * 100)}% speed.`);
  };

  // ---- attaching the recording to a saved song ----
  const attachRef = useRef<HTMLInputElement>(null);
  const attach = async (f: File) => {
    try {
      setBusy('Reading the track…');
      const buf = await decodeFile(f);
      const s = open.doc.tr.settings;
      const x = await analysisSignal(buf, s.channel, s.start, s.end);
      const same = !open.doc.fp || fingerprint(x, ANALYSIS_SR) === open.doc.fp;
      const a = { url: URL.createObjectURL(f), offset: s.start, file: f, buf };
      const next = { ...docRef.current, audio: a };
      docRef.current = next;
      setOpen(next);
      setTp(t => ({ ...t, src: 'rec' }));
      showToast(same ? 'Recording attached.' : 'Attached, but this file differs from the one analysed: playback may be out of step.');
    } catch {
      showToast('This browser could not read that file.');
    } finally { setBusy(''); }
  };

  const keyName = L ? `${tonicName(L.key.tonic, L.key.quality)} ${L.key.quality}` : CL ? CL.key.name : '';
  const prefix = 'ph:';
  const storeNote = storeMode === 'db' ? 'Saved privately to your account.' : storeMode === 'local' ? 'Saved in this browser.' : storeMode === 'loading' ? '' : 'Saving is unavailable here; export to keep it.';

  return (
    <>
      <header class="top">
        <div class="top-in">
          <div class="brand" aria-label="Woodshed">Woodshed</div>
          <div class="top-actions">
            <button type="button" class="on-wood" onClick={() => setSheet('library')}>Library{library?.length ? ` · ${groupTracks(library).length}` : ''}</button>
            <button type="button" class="primary" onClick={() => { setNewInit(null); setSheet('new'); }}>New analysis</button>
          </div>
        </div>
        <div class="song-in">
          <div class="meta">{PART_LABEL[part]}{keyName ? ` · ${keyName}` : ''} · {Math.round(grid.bpm)} BPM · {fmtTime(open.doc.tr.duration)}</div>
          <h1>{open.doc.title}</h1>
          <nav class="partsw" aria-label="Part you are studying">
            {PARTS.map((p, i) => {
              const d = siblings[p.v];
              const on = p.v === part;
              const sub = on ? 'Studying now' : d ? (p.v === 'rhythm' ? `Ready · ${new Set((d.tr.chords ?? []).filter(c => c.q !== 'N').map(c => `${c.root}${c.q}`)).size} chords` : `Ready · ${d.tr.notes.length} notes`) : canDecode ? 'Not decoded yet · decode' : 'Not decoded yet';
              return (
                <button type="button" key={p.v} class={`psw${on ? ' on' : ''}${d ? '' : ' missing'}`} aria-current={on ? 'true' : undefined}
                  aria-keyshortcuts={String(i + 1)} title={`${p.label} (key ${i + 1})`} onClick={() => { if (!on) goPart(p.v); }}>
                  <span class="psw-name">{p.label}</span>
                  <span class="psw-sub">{sub}</span>
                </button>
              );
            })}
          </nav>
          {open.example ? (
            <p class="example-note">Built-in example: original music written for this app, with synthesised audio.</p>
          ) : !open.audio ? (
            <p class="example-note">
              <input ref={attachRef} id="attach" type="file" accept="audio/*,video/*" class="visually-hidden" onChange={e => { const f = (e.currentTarget as HTMLInputElement).files?.[0]; if (f) attach(f); (e.currentTarget as HTMLInputElement).value = ''; }} />
              The recording stays on your device and is not saved.{' '}
              <label for="attach" class="on-wood small filebtn">Attach the track to hear it</label>
            </p>
          ) : null}
          <div class="tabs" role="tablist" aria-label="Sections">
            {TABS.map(t => <button type="button" role="tab" key={t.v} id={`tab-${t.v}`} aria-selected={tab === t.v} aria-controls="panel" class={tab === t.v ? 'on' : ''} onClick={() => { touched.current = true; setTab(t.v); }}>{t.label}</button>)}
          </div>
        </div>
      </header>

      <main id="panel" role="tabpanel" aria-labelledby={`tab-${tab}`} class="main">
        {view.err && <section class="card warn-card"><p>The lesson could not be built: {view.err}</p></section>}
        {tab === 'learn' && part !== 'rhythm' && L && (
          <div class="learn">
            <div class="learn-main">
              <div id="phrases"><PhraseStrip L={L} sel={selP} onSel={pickPhrase} progress={open.doc.progress} prefix={prefix} /></div>
              <PhraseDetail tr={view.tr} L={L} part={part} sel={selP} chunk={chunk} setChunk={c => { setChunk(c); setCustom(null); setWhole(false); }} mode={mode} setMode={setMode} onJump={pickPhrase} chordLesson={CL}
                practise={(c, speed) => { setChunk(c); loopTarget({ kind: 'region', r: regionOf({ sel: selP, chunk: c, barSel: null, custom: null, whole: false }) }, speed); }} />
            </div>
            <div class="learn-side">
              <LeadOverview L={L} part={part} tr={view.tr} sel={selP} onPick={pickPhrase} />
              {part === 'bass' && L.groove && <GrooveCard g={L.groove} />}
            </div>
          </div>
        )}
        {tab === 'learn' && part !== 'rhythm' && !L && !view.err && <section class="card"><h2>No notes found</h2><p>Nothing clear enough to transcribe was found in this section. Try another section, the left or right channel, or another part.</p></section>}
        {tab === 'learn' && part === 'rhythm' && (CL ? <RhythmLearn CL={CL} tr={open.doc.tr} sel={barSel} setSel={pickBars} numerals={numerals} setNumerals={setNumerals} loopRegion={r => loopTarget({ kind: 'region', r }, tp.speed)} />
          : <section class="card"><h2>No chords found</h2><p>No clear harmony was found in this section. Try a section where the guitar strums on its own.</p></section>)}
        {tab === 'practice' && <PracticeView part={part} L={L} CL={CL} progress={open.doc.progress} onRate={onRate} onLoop={loopTarget} />}
        {tab === 'fix' && (
          <>
            <FixSettings part={part} ov={open.doc.ov} setOv={setOv} tuning={open.doc.tr.settings.tuning} setTuning={setTuning}
              detected={L ? { tonic: L.key.tonic, quality: L.key.quality, flats: L.key.flats } : CL ? { tonic: CL.key.tonic, quality: CL.key.quality, flats: CL.key.flats } : { tonic: 0, quality: 'major', flats: false }}
              bpm={grid.bpm} canUndo={hist.length > 0} undo={undo} />
            {part !== 'rhythm' && L && <NoteFix tr={view.tr} L={L} part={part} sel={selP} setSel={pickPhrase} edit={editNotes} />}
            {CL && (part === 'rhythm' || CL.clarity >= 0.3) && <ChordFix CL={CL} tr={open.doc.tr} edit={fn => updateDoc(d => ({ ...d, tr: { ...d.tr, chords: fn(d.tr.chords ?? []) } }), true)} />}
          </>
        )}
        {tab === 'export' && <ExportView part={part} tr={view.tr} L={L} CL={CL} doc={open.doc} />}
        <p class="foot fine">Analysis runs on this device; the audio is never uploaded. Automatic transcription makes mistakes: trust your ears, and fix what sounds wrong in Fix.</p>
      </main>

      <footer class="transport" aria-label="Playback">
        <button type="button" class={`play${playing ? ' on' : ''}`} onClick={play} aria-label={playing ? 'Stop' : `Play ${region.label}`}>
          <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">{playing ? <rect x="6" y="6" width="12" height="12" rx="1.5" class="fill" /> : <path d="M8 5 L19 12 L8 19 Z" class="fill" />}</svg>
        </button>
        <div class="tp-info">
          <div class="tp-label">{region.label}</div>
          <LiveTime region={region} busy={busy} />
        </div>
        <button type="button" class={`tog${tp.loop ? ' on' : ''}`} aria-pressed={tp.loop} aria-keyshortcuts="L" onClick={() => setTp({ ...tp, loop: !tp.loop })}>Loop</button>
        <button type="button" class="secondary stage-open" aria-keyshortcuts="F" onClick={() => setStage(true)} title="Stage view: big controls for practising (F)">Stage</button>
        <div class="tp-row2">
        <Seg id="tp-what" label="What to play" small value={whole ? 'all' : 'sel'}
          options={[{ v: 'sel', label: part === 'rhythm' ? 'Selection' : 'Phrase', hint: 'Loop what you are learning' }, { v: 'all', label: 'Whole track', hint: part === 'rhythm' ? 'Play along from start to end' : 'Play along from start to end; the lesson follows the solo' }]}
          onChange={v => { touched.current = true; setWholeMode(v === 'all'); }} />
        <div class="speed" role="group" aria-label="Speed">
          <button type="button" aria-label="Slower" onClick={() => bump(-0.05)}>−</button>
          <output aria-live="polite">{Math.round(tp.speed * 100)}%</output>
          <button type="button" aria-label="Faster" onClick={() => bump(0.05)}>+</button>
        </div>
        <Seg id="tp-src" label="Sound" small value={tp.src} options={[{ v: 'rec', label: 'Recording', hint: open.audio ? 'The track itself, slowed without changing pitch' : 'Attach the track to hear it' }, { v: 'synth', label: 'Synth', hint: 'Only the transcribed part, played by a synth' }]} onChange={v => setTp({ ...tp, src: v })} />
        <button type="button" class="secondary small mix-open" aria-keyshortcuts="X" aria-label={`Mix: ${tp.src === 'rec' && open.audio ? mixSummary(mix) : 'settings'}`} onClick={() => setSheet('mix')} title="Mix: bring the part forward, or layer the synth over the recording (X)">
          <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M6 4 V20 M12 4 V20 M18 4 V20" class="stroke thin" /><rect x="3.5" y="12" width="5" height="3" rx="1" class="fill" /><rect x="9.5" y="7" width="5" height="3" rx="1" class="fill" /><rect x="15.5" y="14" width="5" height="3" rx="1" class="fill" /></svg>
          <span>{tp.src === 'rec' && open.audio ? mixSummary(mix) : 'Mix'}</span>
        </button>
        <details class="tp-more">
          <summary aria-label="More playback options"><svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><circle cx="5" cy="12" r="2" class="fill" /><circle cx="12" cy="12" r="2" class="fill" /><circle cx="19" cy="12" r="2" class="fill" /></svg></summary>
          <div class="tp-pop">
            <label class="check"><input type="checkbox" id="tp-count" checked={tp.countIn} onChange={e => setTp({ ...tp, countIn: (e.currentTarget as HTMLInputElement).checked })} /> Count in one bar</label>
            <label class="check"><input type="checkbox" id="tp-click" checked={tp.click} onChange={e => setTp({ ...tp, click: (e.currentTarget as HTMLInputElement).checked })} /> Metronome click</label>
            <button type="button" class="ghost small" onClick={e => { (e.currentTarget.closest('details') as HTMLDetailsElement | null)?.removeAttribute('open'); setSheet('keys'); }}>Keyboard and pedal shortcuts <kbd>?</kbd></button>
          </div>
        </details>
        </div>
      </footer>

      {stage && (
        <Stage part={part} tr={view.tr} L={L} CL={CL} sel={selP} region={region} playing={playing} busy={busy} speed={tp.speed} loop={tp.loop}
          partLabel={`${PART_LABEL[part]} · ${open.doc.title}`} onPlay={play} onStep={step} onSpeed={bump} onLoop={() => setTp(t => ({ ...t, loop: !t.loop }))} onClose={() => setStage(false)} />
      )}
      {toast && <div class="toast" role="status">{toast}</div>}
      <Sheet open={sheet === 'mix'} onClose={() => setSheet(null)} title="Mix">
        <MixPanel mix={mix} onChange={setMix} part={part} partLabel={PART_LABEL[part]} hasRecording={!!open.audio} synth={tp.src === 'synth'}
          onRecording={() => setTp(t => ({ ...t, src: 'rec' }))} />
      </Sheet>
      <Sheet open={sheet === 'keys'} onClose={() => setSheet(null)} title="Shortcuts">
        <p class="fine">For practising with the instrument in your hands. A page-turner pedal works too: it sends Page Up and Page Down.</p>
        <Shortcuts />
      </Sheet>

      <Sheet open={sheet === 'new'} onClose={() => { engine.cancel(); setSheet(null); }} title="New analysis" wide>
        <NewAnalysis init={newInit} analyse={engine.analyse} cancel={engine.cancel} storeNote={storeNote}
          onDone={(docs, audio) => {
            setSheet(null);
            if (!docs.length) return;
            // adding one part to a track keeps the section the player was in
            const adding = docs.length === 1 && !!newInit?.group;
            const first = docs[0];
            setLibrary(lib => [...docs, ...(lib ?? []).filter(x => !docs.some(d => d.id === x.id))]);
            if (adding) { const t = tab; openDoc(first, audio); setTab(t); } else openDoc(first, audio);
            if (store.mode === 'db' || store.mode === 'local') {
              Promise.all(docs.map(d => store.save(d))).catch(e => showToast(e instanceof Error ? e.message : 'Could not save.'));
            } else showToast('Saving is unavailable here. Use Export to keep this analysis.');
            if (docs.length > 1) showToast(`Decoded ${docs.length} parts. Switch between them at the top, or press 1, 2 and 3.`);
          }} />
      </Sheet>
      <Sheet open={sheet === 'library'} onClose={() => setSheet(null)} title="Library">
        <Library docs={library} mode={storeMode} currentId={open.example ? null : open.doc.id}
          onOpen={d => { setSheet(null); touched.current = true; openDoc(d, null); }}
          onRename={(d, title) => {
            const nd = { ...d, title };
            if (!open.example && open.doc.id === d.id) updateDoc(x => ({ ...x, title }));
            else store.save(nd).catch(() => showToast('Could not rename.'));
            setLibrary(lib => (lib ?? []).map(x => (x.id === d.id ? nd : x)));
          }}
          onDelete={d => {
            store.remove(d.id).then(() => {
              setLibrary(lib => (lib ?? []).filter(x => x.id !== d.id));
              if (!open.example && open.doc.id === d.id) openExample(d.part);
              showToast('Deleted.');
            }).catch(() => showToast('Could not delete.'));
          }}
          onImport={d => {
            const exists = (library ?? []).some(x => x.id === d.id);
            const doc = exists ? { ...d, id: d.id + '-' + Math.random().toString(36).slice(2, 6) } : d;
            setSheet(null);
            openDoc(doc, null);
            if (store.mode === 'db' || store.mode === 'local') store.save(doc).then(() => setLibrary(lib => [doc, ...(lib ?? [])])).catch(e => showToast(e instanceof Error ? e.message : 'Could not save.'));
          }} />
      </Sheet>
    </>
  );
}

function LiveTime({ region, busy }: { region: Region; busy: string }) {
  const pos = usePos();
  // a two-second phrase needs tenths, or the clock looks frozen
  const tenths = region.to - region.from < 20;
  const f = (s: number) => (tenths ? `${fmtTime(s)}.${Math.floor((s % 1) * 10)}` : fmtTime(s));
  return <div class="fine tp-time">{busy || `${f(Math.max(0, pos ?? region.from))} / ${f(region.to)}`}</div>;
}

// ------------------------------------------------------------------ boot

function start(data: unknown) {
  const root = document.getElementById('app');
  if (!root) return;
  root.textContent = '';
  render(<App boot={cleanSnap(data)} />, root);
}
const h = hot();
if (h?.ready) h.ready(start); else start(h?.data ?? {});

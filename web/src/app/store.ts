// Saved analyses and practice progress. With the platform's database, each song is one private
// document under data/users/<id>/ (nobody else can read it, not even the page's owner); without
// it, the browser's localStorage, with a visible note. Imported files are validated field by
// field into fresh objects: nothing from a file is trusted or merged as-is.

import type { Chord, ChordQuality, Note, Overrides, Part, Settings, Transcription } from '../engine/types.ts';

export interface Card { ease: number; ivl: number; due: number; reps: number; lapses: number; last?: number; spd?: number } // spd: practice tempo (share of full speed)
export interface Progress { cards: Record<string, Card>; log: Record<string, number> } // log: epoch day -> minutes
export interface SongDoc {
  v: 1;
  id: string;
  title: string;
  created: number;
  updated: number;
  part: Part;
  tr: Transcription;
  ov: Overrides;
  progress: Progress;
  fp?: string;            // fingerprint of the source audio, to recognise it when re-attached
  group?: string;         // the parts of one track analysed together share a group
}
export interface SongMeta { id: string; title: string; part: Part; updated: number; key?: string }

const LS_KEY = 'woodshed.songs.v1';
const MAX_DOC = 240_000;

// ---------- dates (local) ----------
export const today = (): number => { const d = new Date(); return Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 864e5); };

// ---------- spaced repetition (SM-2, four buttons) ----------
export const newCard = (): Card => ({ ease: 2.5, ivl: 0, due: today(), reps: 0, lapses: 0 });
export function rate(c: Card, q: 1 | 2 | 3 | 4): Card {
  const n = { ...c, last: today() };
  if (q === 1) { n.reps = 0; n.lapses++; n.ivl = 0; n.ease = Math.max(1.3, n.ease - 0.2); }
  else if (q === 2) { n.ivl = Math.max(1, Math.round(Math.max(1, n.ivl) * 1.2)); n.ease = Math.max(1.3, n.ease - 0.15); n.reps++; }
  else if (q === 3) { n.ivl = n.reps === 0 ? 1 : n.reps === 1 ? 3 : Math.round(n.ivl * n.ease); n.reps++; }
  else { n.ivl = n.reps === 0 ? 3 : Math.round(Math.max(1, n.ivl) * n.ease * 1.3); n.ease += 0.15; n.reps++; }
  n.due = today() + n.ivl;
  // tempo ladder: clean runs earn 5% (10% when easy), a miss steps back
  const sp = c.spd ?? 0.7;
  n.spd = Math.round(Math.max(0.4, Math.min(1, q === 1 ? sp - 0.05 : q === 2 ? sp : q === 3 ? sp + 0.05 : sp + 0.1)) * 100) / 100;
  return n;
}
export const dueIn = (c?: Card) => (c ? c.due - today() : 0);

// ---------- compact storage form ----------
const r3 = (x: number) => Math.round(x * 1000) / 1000;
function pack(tr: Transcription): Transcription {
  const notes = tr.notes.map(n => {
    const o: Note = { ...n, t: r3(n.t), d: r3(n.d), vel: Math.round(n.vel * 100) / 100, conf: Math.round(n.conf * 100) / 100 };
    if (n.cont) o.cont = n.cont.map(v => Math.round(v * 10) / 10);
    return o;
  });
  const { contour: _drop, ...rest } = tr;
  return { ...rest, notes };
}

// ---------- validation of anything read back or imported ----------
const ARTS = new Set(['pick', 'hammer', 'pull', 'tap', 'slide', 'legato']);
const QUALS = new Set<ChordQuality>(['maj', 'min', '5', '7', 'm7', 'maj7', 'sus4', 'sus2', 'dim', 'N']);
const PARTS = new Set(['lead', 'rhythm', 'bass']);
const TUNING_IDS = new Set(['std', 'eb', 'd', 'dropd', 'dropc', 'bass', 'basseb', 'bass5']);
const num = (v: unknown, lo: number, hi: number): number | undefined => (typeof v === 'number' && Number.isFinite(v) && v >= lo && v <= hi ? v : undefined);
const str = (v: unknown, max: number): string | undefined => (typeof v === 'string' ? v.slice(0, max) : undefined);
const int = (v: unknown, lo: number, hi: number) => { const x = num(v, lo, hi); return x !== undefined ? Math.round(x) : undefined; };

function cleanNote(o: unknown, i: number): Note | undefined {
  if (!o || typeof o !== 'object') return undefined;
  const r = o as Record<string, unknown>;
  const t = num(r.t, 0, 7200), d = num(r.d, 0.001, 120), p = int(r.p, 0, 127);
  if (t === undefined || d === undefined || p === undefined) return undefined;
  const n: Note = {
    id: str(r.id, 24)?.replace(/[^\w-]/g, '') || 'n' + i, t, d, p,
    vel: num(r.vel, 0, 1) ?? 0.8, conf: num(r.conf, 0, 1) ?? 0.5,
    art: (typeof r.art === 'string' && ARTS.has(r.art) ? r.art : 'pick') as Note['art'],
  };
  const b = num(r.bend, -0.01, 4); if (b) n.bend = b;
  if (r.release === true) n.release = true;
  if (r.prebend === true) n.prebend = true;
  if (r.slideIn === 'below' || r.slideIn === 'above') n.slideIn = r.slideIn;
  if (r.slideOut === 'down' || r.slideOut === 'up') n.slideOut = r.slideOut;
  const dv = num(r.dive, 0, 48); if (dv) n.dive = dv;
  if (r.vib && typeof r.vib === 'object') {
    const v = r.vib as Record<string, unknown>;
    const rate = num(v.rate, 0.5, 20), depth = num(v.depth, 0, 4);
    if (rate !== undefined && depth !== undefined) n.vib = { rate, depth, kind: v.kind === 'bar' ? 'bar' : 'finger' };
  }
  const tm = num(r.trem, 1, 40); if (tm) n.trem = tm;
  if (r.harm === true) n.harm = true;
  if (Array.isArray(r.cont) && r.cont.length <= 6000) n.cont = r.cont.map(v => num(v, -48, 48) ?? 0);
  const s = int(r.str, 0, 6), f = int(r.fret, 0, 30);
  if (s !== undefined && f !== undefined) { n.str = s; n.fret = f; }
  if (r.locked === true) n.locked = true;
  return n;
}

function cleanChord(o: unknown): Chord | undefined {
  if (!o || typeof o !== 'object') return undefined;
  const r = o as Record<string, unknown>;
  const t = num(r.t, 0, 7200), d = num(r.d, 0.001, 7200), root = int(r.root, 0, 11);
  if (t === undefined || d === undefined || root === undefined || typeof r.q !== 'string' || !QUALS.has(r.q as ChordQuality)) return undefined;
  const c: Chord = { t, d, root, q: r.q as ChordQuality, conf: num(r.conf, 0, 1) ?? 0.5 };
  const bass = int(r.bass, 0, 11); if (bass !== undefined) c.bass = bass;
  if (r.locked === true) c.locked = true;
  return c;
}

/** Rebuild a transcription from untrusted JSON; throws with a readable reason. */
export function cleanTranscription(o: unknown): Transcription {
  if (!o || typeof o !== 'object') throw new Error('This file does not hold an analysis.');
  const r = o as Record<string, unknown>;
  if (r.v !== 1) throw new Error('Unknown analysis format version.');
  const s = (r.settings ?? {}) as Record<string, unknown>;
  const part = (typeof s.part === 'string' && PARTS.has(s.part) ? s.part : 'lead') as Part;
  const settings: Settings = {
    part,
    instrument: part === 'bass' ? 'bass' : 'guitar',
    tuning: typeof s.tuning === 'string' && TUNING_IDS.has(s.tuning) ? s.tuning : part === 'bass' ? 'bass' : 'std',
    channel: s.channel === 'left' || s.channel === 'right' || s.channel === 'side' ? s.channel : 'mix',
    start: num(s.start, 0, 36000) ?? 0,
    end: num(s.end, 0, 36000) ?? 0,
  };
  const g = (r.grid ?? {}) as Record<string, unknown>;
  const beats = Array.isArray(g.beats) ? g.beats.slice(0, 40000).map(v => num(v, -10, 7300)).filter((v): v is number => v !== undefined) : [];
  for (let i = 1; i < beats.length; i++) if (beats[i] <= beats[i - 1]) throw new Error('The beat grid in this file is out of order.');
  const notesIn = Array.isArray(r.notes) ? r.notes : [];
  if (notesIn.length > 30000) throw new Error('Too many notes in this file.');
  const chordsIn = Array.isArray(r.chords) ? r.chords : [];
  if (chordsIn.length > 20000) throw new Error('Too many chords in this file.');
  const strumsIn = Array.isArray(r.strums) ? r.strums : [];
  if (strumsIn.length > 60000) throw new Error('Too many strums in this file.');
  const notes = notesIn.map(cleanNote).filter((n): n is Note => !!n).sort((a, b) => a.t - b.t);
  const ids = new Set<string>();
  notes.forEach((n, i) => { while (ids.has(n.id)) n.id = n.id + '_' + i; ids.add(n.id); });
  return {
    v: 1,
    id: str(r.id, 40)?.replace(/[^\w-]/g, '') || 'imported',
    title: str(r.title, 120) || 'Imported analysis',
    created: num(r.created, 0, 1e14) ?? Date.now(),
    settings,
    duration: num(r.duration, 0, 7200) ?? (notes.length ? notes[notes.length - 1].t + notes[notes.length - 1].d : 0),
    tuningCents: num(r.tuningCents, -60, 60) ?? 0,
    grid: {
      bpm: num(g.bpm, 20, 400) ?? 120, beats,
      downbeat: int(g.downbeat, 0, 3) ?? 0, beatsPerBar: int(g.beatsPerBar, 2, 12) ?? 4, confidence: num(g.confidence, 0, 1) ?? 0,
    },
    notes,
    chords: chordsIn.map(cleanChord).filter((c): c is Chord => !!c).sort((a, b) => a.t - b.t),
    strums: strumsIn.map(x => (x && typeof x === 'object' ? { t: num((x as Record<string, unknown>).t, 0, 7200), a: num((x as Record<string, unknown>).a, 0, 1) ?? 0.5 } : undefined))
      .filter((x): x is { t: number; a: number } => !!x && x.t !== undefined),
  };
}

function cleanProgress(o: unknown): Progress {
  const out: Progress = { cards: {}, log: {} };
  if (!o || typeof o !== 'object') return out;
  const r = o as Record<string, unknown>;
  if (r.cards && typeof r.cards === 'object') {
    for (const [k, v] of Object.entries(r.cards as Record<string, unknown>).slice(0, 5000)) {
      if (!/^[\w:.-]{1,60}$/.test(k) || !v || typeof v !== 'object') continue;
      const c = v as Record<string, unknown>;
      const card: Card = { ease: num(c.ease, 1.3, 5) ?? 2.5, ivl: int(c.ivl, 0, 3650) ?? 0, due: int(c.due, 0, 1e6) ?? today(), reps: int(c.reps, 0, 1e5) ?? 0, lapses: int(c.lapses, 0, 1e5) ?? 0 };
      const last = int(c.last, 0, 1e6); if (last !== undefined) card.last = last;
      const spd = num(c.spd, 0.3, 1); if (spd !== undefined) card.spd = spd;
      out.cards[k] = card;
    }
  }
  if (r.log && typeof r.log === 'object') for (const [k, v] of Object.entries(r.log as Record<string, unknown>).slice(-400)) { const m = num(v, 0, 1440); if (/^\d{1,7}$/.test(k) && m !== undefined) out.log[k] = m; }
  return out;
}

function cleanOverrides(o: unknown): Overrides {
  const out: Overrides = {};
  if (!o || typeof o !== 'object') return out;
  const r = o as Record<string, unknown>;
  const t = int(r.tonic, 0, 11); if (t !== undefined) out.tonic = t;
  if (typeof r.mode === 'string' && /^[a-z]{2,12}$/.test(r.mode)) out.mode = r.mode;
  const b = num(r.bpm, 20, 400); if (b !== undefined) out.bpm = b;
  const d = int(r.downbeatShift, -3, 3); if (d) out.downbeatShift = d;
  return out;
}

export function cleanSong(o: unknown): SongDoc {
  if (!o || typeof o !== 'object') throw new Error('This file does not hold a saved song.');
  const r = o as Record<string, unknown>;
  // a bare transcription is accepted too
  const trIn = r.tr ?? o;
  const tr = cleanTranscription(trIn);
  return {
    v: 1,
    id: str(r.id, 40)?.replace(/[^\w-]/g, '') || tr.id,
    title: str(r.title, 120) || tr.title,
    created: num(r.created, 0, 1e14) ?? tr.created,
    updated: num(r.updated, 0, 1e14) ?? Date.now(),
    part: tr.settings.part ?? 'lead',
    tr,
    ov: cleanOverrides(r.ov),
    progress: cleanProgress(r.progress),
    fp: str(r.fp, 80),
    group: str(r.group, 40)?.replace(/[^\w-]/g, '') || undefined,
  };
}

/** Songs that are parts of the same track and section: analysed together, or (older songs) from the same audio. */
export function sameTrack(a: SongDoc, b: SongDoc): boolean {
  if (a.id === b.id) return true;
  if (a.group || b.group) return !!a.group && a.group === b.group;
  return !!a.fp && a.fp === b.fp && a.tr.settings.start === b.tr.settings.start && a.tr.settings.end === b.tr.settings.end;
}

// ---------- the store ----------
type Db = {
  collection: (p: string) => { get: () => Promise<{ docs: { id: string; data: () => unknown }[] }> };
  doc: (p: string) => { get: () => Promise<{ exists: boolean; data: () => unknown }>; set: (v: unknown) => Promise<void>; delete: () => Promise<void> };
};
type ClaudeApi = { use: (name: string) => Promise<unknown> };
const claudeApi = (): ClaudeApi | undefined => (window as unknown as { claude?: ClaudeApi }).claude;

export class SongStore {
  private db: Db | null = null;
  private uid: string | null = null;
  mode: 'loading' | 'db' | 'local' | 'none' = 'loading';
  private writing = new Map<string, Promise<void>>();

  /** Resolves once we know where songs live. Never rejects. */
  async init(): Promise<void> {
    const api = claudeApi();
    if (!api) { this.mode = this.localOk() ? 'local' : 'none'; return; }
    try {
      const [db, user] = await Promise.all([api.use('db'), api.use('user')]) as [Db | null, { id?: () => Promise<string> } | null];
      const uid = db && user?.id ? await user.id() : null;
      if (db && uid) { this.db = db; this.uid = uid; this.mode = 'db'; return; }
    } catch { /* fall through */ }
    this.mode = this.localOk() ? 'local' : 'none';
  }
  private localOk() { try { localStorage.setItem('woodshed.t', '1'); localStorage.removeItem('woodshed.t'); return true; } catch { return false; } }
  private readLocal(): Record<string, unknown> {
    try { return JSON.parse(localStorage.getItem(LS_KEY) || '{}') ?? {}; } catch { return {}; }
  }

  async list(): Promise<SongDoc[]> {
    const out: SongDoc[] = [];
    if (this.mode === 'db' && this.db && this.uid) {
      const snap = await withTimeout(this.db.collection('data/users/' + this.uid).get(), 10000);
      for (const d of snap.docs) { try { out.push(cleanSong(d.data())); } catch { /* skip a damaged entry */ } }
    } else if (this.mode === 'local') {
      for (const v of Object.values(this.readLocal())) { try { out.push(cleanSong(v)); } catch { /* skip */ } }
    }
    return out.sort((a, b) => b.updated - a.updated);
  }

  async save(doc: SongDoc): Promise<void> {
    let body: SongDoc = { ...doc, tr: pack(doc.tr), updated: Date.now() };
    // a stored document holds at most 256 KiB: drop the pitch curves first, then refuse with a reason
    if (JSON.stringify(body).length > MAX_DOC) {
      body = { ...body, tr: { ...body.tr, notes: body.tr.notes.map(({ cont: _c, ...n }) => n) } };
      if (JSON.stringify(body).length > MAX_DOC) throw new Error('This analysis is too large to save. Analyse a shorter section (a verse, a chorus or one solo).');
    }
    if (this.mode === 'db' && this.db && this.uid) {
      // one write at a time per document
      const prev = this.writing.get(doc.id) ?? Promise.resolve();
      const next = prev.catch(() => {}).then(() => this.db!.doc(`data/users/${this.uid}/${doc.id}`).set(JSON.parse(JSON.stringify(body))));
      this.writing.set(doc.id, next);
      return next;
    }
    if (this.mode === 'local') {
      const all = this.readLocal();
      all[doc.id] = body;
      try { localStorage.setItem(LS_KEY, JSON.stringify(all)); } catch { throw new Error('This browser is out of space for saved songs. Delete one from the library.'); }
    }
  }

  async remove(id: string): Promise<void> {
    if (this.mode === 'db' && this.db && this.uid) { await this.db.doc(`data/users/${this.uid}/${id}`).delete(); return; }
    if (this.mode === 'local') { const all = this.readLocal(); delete all[id]; try { localStorage.setItem(LS_KEY, JSON.stringify(all)); } catch { /* ignore */ } }
  }
}

function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return new Promise((res, rej) => {
    const t = setTimeout(() => rej(new Error('The saved songs took too long to load.')), ms);
    p.then(v => { clearTimeout(t); res(v); }, e => { clearTimeout(t); rej(e); });
  });
}

export const newId = () => 's' + Date.now().toString(36) + Math.random().toString(36).slice(2, 7);

/** A light fingerprint of the source audio: duration plus a hash of a few thousand samples. */
export function fingerprint(x: Float32Array, sr: number): string {
  let h = 2166136261;
  const step = Math.max(1, Math.floor(x.length / 4096));
  for (let i = 0; i < x.length; i += step) { h ^= Math.round(x[i] * 1e4) & 0xffff; h = Math.imul(h, 16777619) >>> 0; }
  return `${(x.length / sr).toFixed(2)}:${h.toString(36)}`;
}

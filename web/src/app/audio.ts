// Audio in the browser: decode a dropped file, prepare the analysis signal, and play either the
// recording (slowed down without changing pitch, by the browser's own time-stretcher) or a synth
// rendering of the transcription. Everything stays on the device.

import type { ChannelMode, Part } from '../engine/types.ts';

export const ANALYSIS_SR = 22050;
export const MAX_FILE_MB = 250;
export const MAX_REGION_S = 360;

let shared: AudioContext | null = null;
export function audioCtx(): AudioContext {
  if (!shared) {
    const C = window.AudioContext ?? (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    shared = new C();
  }
  return shared;
}

export async function decodeFile(file: Blob): Promise<AudioBuffer> {
  const data = await file.arrayBuffer();
  const ctx = audioCtx();
  return await new Promise<AudioBuffer>((res, rej) => {
    const p = ctx.decodeAudioData(data, res, rej);
    if (p && typeof (p as Promise<AudioBuffer>).catch === 'function') (p as Promise<AudioBuffer>).catch(rej);
  });
}

/** Mono by channel mode, trimmed to [start, end), resampled to the analysis rate. */
export async function analysisSignal(buf: AudioBuffer, mode: ChannelMode, start: number, end: number): Promise<Float32Array> {
  const sr = buf.sampleRate;
  const s0 = Math.max(0, Math.floor(start * sr));
  const s1 = Math.min(buf.length, Math.floor((end > start ? end : buf.duration) * sr));
  const n = Math.max(1, s1 - s0);
  const L = buf.getChannelData(0), R = buf.numberOfChannels > 1 ? buf.getChannelData(1) : L;
  const mono = new Float32Array(n);
  for (let i = 0; i < n; i++) {
    const l = L[s0 + i], r = R[s0 + i];
    mono[i] = mode === 'left' ? l : mode === 'right' ? r : mode === 'side' ? (l - r) * 0.5 : (l + r) * 0.5;
  }
  const off = new OfflineAudioContext(1, Math.max(1, Math.ceil((n * ANALYSIS_SR) / sr)), ANALYSIS_SR);
  const b = off.createBuffer(1, n, sr);
  b.copyToChannel(mono, 0);
  const src = off.createBufferSource();
  src.buffer = b;
  src.connect(off.destination);
  src.start();
  const out = await off.startRendering();
  return out.getChannelData(0).slice();
}

/** Peak envelope for a waveform strip. */
export function peaks(buf: AudioBuffer, buckets = 400): number[] {
  const x = buf.getChannelData(0), per = Math.max(1, Math.floor(x.length / buckets));
  const out: number[] = [];
  for (let b = 0; b < buckets; b++) {
    let m = 0;
    for (let i = b * per, e = Math.min(x.length, i + per); i < e; i += 4) m = Math.max(m, Math.abs(x[i]));
    out.push(m);
  }
  const top = Math.max(...out, 1e-6);
  return out.map(v => v / top);
}

/** 16-bit mono WAV, for the built-in examples (played through the same path as a real file). */
export function wavBlob(x: Float32Array, sr: number): Blob {
  const n = x.length, buf = new ArrayBuffer(44 + n * 2), v = new DataView(buf);
  const w = (o: number, s: string) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  w(0, 'RIFF'); v.setUint32(4, 36 + n * 2, true); w(8, 'WAVE'); w(12, 'fmt ');
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, sr, true);
  v.setUint32(28, sr * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true); w(36, 'data'); v.setUint32(40, n * 2, true);
  let pk = 0;
  for (let i = 0; i < n; i++) pk = Math.max(pk, Math.abs(x[i]));
  const g = pk > 0 ? 0.89 / pk : 1;
  for (let i = 0; i < n; i++) v.setInt16(44 + i * 2, Math.max(-32767, Math.min(32767, Math.round(x[i] * g * 32767))), true);
  return new Blob([buf], { type: 'audio/wav' });
}

// ---------- mix ----------

/** How the recording is heard. `focus` lifts the studied part's range with an EQ (the browser has
 * no stems); `guide` layers the decoded part, played by the synth, over the recording in sync. */
export interface Mix { focus: number; rec: number; guide: number }
export const MIX_PRESETS: { id: string; label: string; hint: string; mix: Mix }[] = [
  { id: 'focus', label: 'Focus', hint: 'The recording, with the part you study brought forward', mix: { focus: 0.7, rec: 1, guide: 0 } },
  { id: 'guide', label: 'Focus + guide', hint: 'The synth doubles the part over the recording, so you can pick it out', mix: { focus: 0.7, rec: 0.8, guide: 0.55 } },
  { id: 'orig', label: 'Original', hint: 'The recording as it is', mix: { focus: 0, rec: 1, guide: 0 } },
];
export const DEFAULT_MIX: Mix = MIX_PRESETS[0].mix;
export const presetOf = (m: Mix) => MIX_PRESETS.find(p => p.mix.focus === m.focus && p.mix.rec === m.rec && p.mix.guide === m.guide)?.id ?? 'custom';
export function cleanMix(x: unknown): Mix {
  const o = (x && typeof x === 'object' ? x : {}) as Record<string, unknown>;
  const n = (v: unknown, d: number) => (typeof v === 'number' && Number.isFinite(v) ? Math.max(0, Math.min(1, Math.round(v * 100) / 100)) : d);
  return { focus: n(o.focus, DEFAULT_MIX.focus), rec: n(o.rec, DEFAULT_MIX.rec), guide: n(o.guide, DEFAULT_MIX.guide) };
}

// Where each part sits in a mix: [low shelf Hz, dB], [peak Hz, dB, Q], [high shelf Hz, dB] at full focus.
const FOCUS: Record<Part, { ls: [number, number]; pk: [number, number, number]; hs: [number, number] }> = {
  lead: { ls: [250, -7], pk: [2200, 7, 0.9], hs: [7500, -4] },    // the solo's bite lives at 1-4 kHz
  rhythm: { ls: [160, -5], pk: [1100, 4.5, 0.6], hs: [6000, -2] }, // chords fill the low mids
  bass: { ls: [140, 8], pk: [1300, -6, 0.6], hs: [3500, -7] },     // fundamentals up, the rest down
};

let master: DynamicsCompressorNode | null = null;
/** A safety limiter in front of the speakers, so boosts never clip. */
export function masterOut(): AudioNode {
  const ctx = audioCtx();
  if (!master) {
    master = ctx.createDynamicsCompressor();
    master.threshold.value = -2; master.knee.value = 0; master.ratio.value = 20; master.attack.value = 0.002; master.release.value = 0.15;
    master.connect(ctx.destination);
  }
  return master;
}

// ---------- playback ----------

export interface PlayRequest {
  from: number;          // song seconds
  to: number;
  speed: number;         // 0.25 .. 1
  loop: boolean;
  countIn: number;       // song seconds of count-in (0 = none)
  clicks: number[];      // metronome beat times (song seconds), may start before `from` for the count-in
  accents: Set<number>;  // indices into clicks that are downbeats
}

type Tick = (songTime: number, playing: boolean) => void;

function click(ctx: AudioContext, at: number, accent: boolean, gain = 0.5) {
  const o = ctx.createOscillator(), g = ctx.createGain();
  o.frequency.value = accent ? 1900 : 1300;
  g.gain.setValueAtTime(0, at);
  g.gain.linearRampToValueAtTime(gain, at + 0.002);
  g.gain.exponentialRampToValueAtTime(0.0008, at + 0.05);
  o.connect(g).connect(ctx.destination);
  o.start(at);
  o.stop(at + 0.06);
}

/** Plays the recording through an <audio> element (pitch-preserving slow-down built in). */
export class MediaPlayer {
  el: HTMLAudioElement;
  private raf = 0;
  private req: PlayRequest | null = null;
  private offset: number;  // file seconds where song time 0 sits (the analysis trim start)
  private nextClick = 0;
  private startTimer = 0;
  click = true;
  private g: { ls: BiquadFilterNode; pk: BiquadFilterNode; hs: BiquadFilterNode; rec: GainNode; guide: GainNode } | null = null;
  private mix: Mix = DEFAULT_MIX;
  private part: Part = 'lead';
  private guideBuf: AudioBuffer | null = null;
  private guideSrc: AudioBufferSourceNode | null = null;
  private guideT0 = 0;     // context time when the guide's first sample plays
  private lastCheck = 0;
  constructor(url: string, offset: number, private onTick: Tick) {
    this.el = new Audio();
    this.el.src = url;
    this.el.preload = 'auto';
    const e = this.el as HTMLAudioElement & { preservesPitch?: boolean; mozPreservesPitch?: boolean; webkitPreservesPitch?: boolean };
    e.preservesPitch = true; e.mozPreservesPitch = true; e.webkitPreservesPitch = true;
    this.offset = offset;
  }
  get playing() { return !!this.req; }
  private live = false;
  /** Route the element through the focus EQ (once: an element can feed only one graph). */
  private graph() {
    if (this.g) return this.g;
    try {
      const ctx = audioCtx();
      const src = ctx.createMediaElementSource(this.el);
      const ls = ctx.createBiquadFilter(), pk = ctx.createBiquadFilter(), hs = ctx.createBiquadFilter();
      ls.type = 'lowshelf'; pk.type = 'peaking'; hs.type = 'highshelf';
      const rec = ctx.createGain(), guide = ctx.createGain();
      src.connect(ls).connect(pk).connect(hs).connect(rec).connect(masterOut());
      guide.connect(masterOut());
      this.g = { ls, pk, hs, rec, guide };
      this.applyMix(true);
    } catch { /* no WebAudio routing: the element plays as it is */ }
    return this.g;
  }
  setMix(m: Mix, part: Part) {
    this.mix = m; this.part = part;
    this.applyMix(false);
  }
  private applyMix(now: boolean) {
    const g = this.g;
    if (!g) return;
    const ctx = audioCtx(), f = this.mix.focus, F = FOCUS[this.part], t = ctx.currentTime, tc = now ? 0.001 : 0.06;
    g.ls.frequency.value = F.ls[0]; g.pk.frequency.value = F.pk[0]; g.pk.Q.value = F.pk[2]; g.hs.frequency.value = F.hs[0];
    g.ls.gain.setTargetAtTime(F.ls[1] * f, t, tc);
    g.pk.gain.setTargetAtTime(F.pk[1] * f, t, tc);
    g.hs.gain.setTargetAtTime(F.hs[1] * f, t, tc);
    // make up for the boost so turning focus up does not just make everything louder
    const boost = Math.max(0, F.ls[1], F.pk[1], F.hs[1]) * f;
    g.rec.gain.setTargetAtTime(this.mix.rec * Math.pow(10, (-0.5 * boost) / 20), t, tc);
    g.guide.gain.setTargetAtTime(this.mix.guide * 0.9, t, tc);
  }
  /** The synth's take on the part for [from, to) at the request's speed, no count-in and no clicks. */
  setGuide(samples: Float32Array | null, sr: number) {
    this.stopGuide();
    if (!samples) { this.guideBuf = null; return; }
    const ctx = audioCtx();
    this.guideBuf = ctx.createBuffer(1, samples.length, sr);
    this.guideBuf.getChannelData(0).set(samples);
    if (this.live && this.req) this.startGuide(this.el.currentTime - this.offset);
  }
  private startGuide(songT: number) {
    this.stopGuide();
    const r = this.req, g = this.graph();
    if (!r || !g || !this.guideBuf) return;
    const ctx = audioCtx(), at = Math.max(0, (songT - r.from) / r.speed);
    if (at >= this.guideBuf.duration) return;
    const src = ctx.createBufferSource();
    src.buffer = this.guideBuf;
    src.connect(g.guide);
    const t0 = ctx.currentTime + 0.01;
    src.start(t0, at);
    this.guideSrc = src;
    this.guideT0 = t0 - at;
    this.lastCheck = performance.now();
  }
  private stopGuide() {
    if (this.guideSrc) { try { this.guideSrc.stop(); } catch { /* already stopped */ } this.guideSrc.disconnect(); }
    this.guideSrc = null;
  }
  /** Call from the click that starts playback: the element is started (muted) right away, which
   * satisfies autoplay rules, then un-muted when the count-in ends. */
  play(r: PlayRequest) {
    this.stop();
    this.req = r;
    const ctx = audioCtx();
    ctx.resume().catch(() => {});
    this.graph();
    const el = this.el;
    el.playbackRate = r.speed;
    try { el.currentTime = this.offset + r.from; } catch { /* not seekable yet: starts at 0 */ }
    this.nextClick = r.clicks.findIndex(c => c >= r.from - 1e-3);
    if (this.nextClick < 0) this.nextClick = r.clicks.length;
    const lead = r.countIn / r.speed;
    if (lead > 0.01) {
      el.muted = true;
      el.play().then(() => { if (this.req === r && !this.live) el.pause(); }).catch(() => {});
      const t0 = ctx.currentTime + 0.05;
      r.clicks.forEach((c, i) => { if (c < r.from - 1e-3) click(ctx, t0 + (c - (r.from - r.countIn)) / r.speed, r.accents.has(i)); });
      this.startTimer = window.setTimeout(() => {
        if (this.req !== r) return;
        el.pause();
        try { el.currentTime = this.offset + r.from; } catch { /* ignore */ }
        el.muted = false;
        this.live = true;
        el.play().then(() => { if (this.req === r) this.startGuide(r.from); }).catch(() => { this.stop(); this.onTick(r.from, false); });
        this.loop();
      }, lead * 1000 + 50);
    } else {
      el.muted = false;
      this.live = true;
      el.play().then(() => { if (this.req === r) this.startGuide(el.currentTime - this.offset); }).catch(() => { this.stop(); this.onTick(r.from, false); });
      this.loop();
    }
  }
  setRate(speed: number) { this.el.playbackRate = speed; if (this.req) this.req = { ...this.req, speed }; }
  private loop = () => {
    const r = this.req;
    if (!r) return;
    const ctx = audioCtx();
    const t = this.el.currentTime - this.offset;
    if (t >= r.to) {
      if (r.loop) {
        this.el.currentTime = this.offset + r.from;
        this.nextClick = r.clicks.findIndex(c => c >= r.from - 1e-3);
        if (this.nextClick < 0) this.nextClick = r.clicks.length;
        if (this.guideBuf) this.startGuide(r.from);
      } else { this.stop(); this.onTick(r.to, false); return; }
    } else if (this.guideSrc && !this.el.paused && performance.now() - this.lastCheck > 500) {
      // the element and the audio clock drift apart slowly: re-align when they differ audibly
      this.lastCheck = performance.now();
      const guideSong = r.from + (ctx.currentTime - this.guideT0) * r.speed;
      if (Math.abs(guideSong - t) > 0.04 * r.speed + 0.02) this.startGuide(t);
    }
    if (this.click && !this.el.paused) {
      while (this.nextClick < r.clicks.length && r.clicks[this.nextClick] < t + 0.12 * r.speed) {
        const c = r.clicks[this.nextClick];
        if (c >= t - 0.02) click(ctx, ctx.currentTime + Math.max(0, (c - t) / r.speed), r.accents.has(this.nextClick), 0.35);
        this.nextClick++;
      }
    }
    this.onTick(t, true);
    this.raf = requestAnimationFrame(this.loop);
  };
  stop() {
    clearTimeout(this.startTimer);
    cancelAnimationFrame(this.raf);
    this.stopGuide();
    if (!this.el.paused) this.el.pause();
    this.el.muted = false;
    this.live = false;
    this.req = null;
  }
  dispose() { this.stop(); this.guideBuf = null; this.el.removeAttribute('src'); this.el.load(); }
}

/** Plays a rendered buffer (the synth). The render already holds speed, count-in and clicks. */
export class BufferPlayer {
  private src: AudioBufferSourceNode | null = null;
  private raf = 0;
  private started = 0;
  private req: PlayRequest | null = null;
  private dur = 0;
  constructor(private onTick: Tick) {}
  get playing() { return !!this.req; }
  async play(r: PlayRequest, samples: Float32Array, sr: number) {
    this.stop();
    const ctx = audioCtx();
    await ctx.resume().catch(() => {});
    const buf = ctx.createBuffer(1, samples.length, sr);
    buf.getChannelData(0).set(samples);
    const src = ctx.createBufferSource();
    src.buffer = buf;
    const lead = r.countIn / r.speed;
    this.dur = buf.duration;
    if (r.loop && this.dur - lead > 0.2) { src.loop = true; src.loopStart = lead; src.loopEnd = this.dur; }
    src.connect(ctx.destination);
    this.started = ctx.currentTime + 0.03;
    src.start(this.started);
    src.onended = () => { if (this.src === src) { this.stop(); this.onTick(r.to, false); } };
    this.src = src;
    this.req = r;
    this.loop();
  }
  private loop = () => {
    const r = this.req;
    if (!r) return;
    const ctx = audioCtx();
    let tau = Math.max(0, ctx.currentTime - this.started);
    const lead = r.countIn / r.speed;
    if (r.loop && tau > lead && this.dur - lead > 0.2) tau = lead + ((tau - lead) % (this.dur - lead));
    this.onTick(r.from - r.countIn + tau * r.speed, true);
    this.raf = requestAnimationFrame(this.loop);
  };
  stop() {
    cancelAnimationFrame(this.raf);
    if (this.src) { try { this.src.onended = null; this.src.stop(); } catch { /* already stopped */ } this.src.disconnect(); }
    this.src = null;
    this.req = null;
  }
}

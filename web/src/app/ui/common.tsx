// Shared pieces: the playhead bus, segmented controls, the sheet (modal dialog), stat bars,
// mnemonic cards and the "ask Claude to explain it another way" panel.

import type { ComponentChildren } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import type { Mnemonic } from '../../engine/types.ts';
import { capability, type SampleFn } from '../platform.ts';

// ---------- playhead: only the pictures that follow it re-render, ~30 times a second ----------
type PosFn = (t: number | null) => void;
export const posBus = {
  t: null as number | null,
  subs: new Set<PosFn>(),
  set(t: number | null) {
    if (t !== null && this.t !== null && Math.abs(t - this.t) < 1 / 40) return;
    this.t = t;
    this.subs.forEach(f => f(t));
  },
};
export function usePos(): number | null {
  const [t, setT] = useState<number | null>(posBus.t);
  useEffect(() => { posBus.subs.add(setT); return () => { posBus.subs.delete(setT); }; }, []);
  return t;
}

// ---------- controls ----------
export function Seg<T extends string | number>({ id, label, value, options, onChange, small }: {
  id: string; label: string; value: T; options: { v: T; label: string; hint?: string }[]; onChange: (v: T) => void; small?: boolean;
}) {
  return (
    <div class={`seg${small ? ' small' : ''}`} role="radiogroup" aria-label={label} id={id}>
      {options.map(o => (
        <button key={String(o.v)} type="button" role="radio" aria-checked={o.v === value} class={o.v === value ? 'on' : ''} onClick={() => onChange(o.v)} title={o.hint}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Sheet({ open, onClose, title, children, wide }: { open: boolean; onClose: () => void; title: string; children: ComponentChildren; wide?: boolean }) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) { try { d.showModal(); } catch { d.setAttribute('open', ''); } }
    if (!open && d.open) d.close();
  }, [open]);
  return (
    <dialog ref={ref} class={`sheet${wide ? ' wide' : ''}`} aria-label={title} onClose={onClose} onCancel={e => { e.preventDefault(); onClose(); }}
      onClick={e => { if (e.target === ref.current) onClose(); }}>
      <div class="sheet-in">
        <div class="sheet-head">
          <h2>{title}</h2>
          <button type="button" class="ghost icon" onClick={onClose} aria-label="Close">
            <svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true"><path d="M6 6 L18 18 M18 6 L6 18" class="stroke" /></svg>
          </button>
        </div>
        {open ? children : null}
      </div>
    </dialog>
  );
}

export function StatBars({ rows }: { rows: { label: string; value: number; text: string; hot?: boolean }[] }) {
  return (
    <div class="bars">
      {rows.map(r => (
        <div class="bar-row" key={r.label}>
          <span class="bar-label">{r.label}</span>
          <span class="bar-track"><span class={`bar-fill${r.hot ? ' hot' : ''}`} style={{ width: `${Math.round(Math.max(0, Math.min(1, r.value)) * 100)}%` }} /></span>
          <span class="bar-val">{r.text}</span>
        </div>
      ))}
    </div>
  );
}

const KIND: Record<Mnemonic['kind'], string> = { story: 'Story', chant: 'Chant', rhythm: 'Rhythm', shape: 'Shape', interval: 'Interval', technique: 'Technique' };
export function Mnemonics({ items }: { items: Mnemonic[] }) {
  if (!items.length) return null;
  return (
    <div class="mnems">
      {items.map((m, i) => (
        <div class="mnem" key={i}>
          <div class="mnem-k">{m.label.toLowerCase().startsWith(KIND[m.kind].toLowerCase()) ? m.label : `${KIND[m.kind]} · ${m.label}`}</div>
          <p>{m.text}</p>
        </div>
      ))}
    </div>
  );
}

export function Bullets({ items, max }: { items: string[]; max?: number }) {
  const [all, setAll] = useState(false);
  if (!items.length) return null;
  const shown = all || !max ? items : items.slice(0, max);
  return (
    <>
      <ul class="bullets">{shown.map((t, i) => <li key={i}>{t}</li>)}</ul>
      {max && items.length > max && <button type="button" class="link" onClick={() => setAll(!all)}>{all ? 'Show less' : `Show ${items.length - max} more`}</button>}
    </>
  );
}

// ---------- ask Claude ----------
export function AskClaude({ prompt, label }: { prompt: () => string; label: string }) {
  const [sample, setSample] = useState<SampleFn | null | undefined>(undefined);
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState('');
  const ctl = useRef<AbortController | null>(null);
  useEffect(() => { let live = true; capability<SampleFn>('sample').then(s => { if (live) setSample(s); }); return () => { live = false; ctl.current?.abort(); }; }, []);
  if (!sample) return null;
  const ask = async () => {
    setBusy(true); setErr(''); setText('');
    ctl.current = new AbortController();
    try {
      const r = await sample(prompt(), { onText: u => setText(u.text), signal: ctl.current.signal, modelTier: 'default' });
      setText(r.text + (r.truncated ? '\n\n(The answer was cut short.)' : ''));
    } catch (e) {
      const code = (e as { code?: string })?.code;
      if (code === 'not_granted') { setSample(null); return; }
      if ((e as { name?: string })?.name === 'AbortError') return;
      setErr(code === 'rate_limited' ? 'Claude is busy right now. Try again in a minute.' : 'Claude could not answer this time.');
    } finally { setBusy(false); }
  };
  return (
    <section class="ask">
      <div class="ask-row">
        <button type="button" class="secondary" onClick={ask} disabled={busy}>{busy ? 'Asking Claude…' : label}</button>
        {busy && <button type="button" class="ghost" onClick={() => ctl.current?.abort()}>Stop</button>}
      </div>
      <p class="fine">Sends the notes, theory and techniques shown here (never the file or its title) and returns a plain-language explanation.</p>
      {err && <p class="warn" role="status">{err}</p>}
      {text && <div class="answer" aria-live="polite">{text}</div>}
    </section>
  );
}

export const pct = (x: number) => `${Math.round(x * 100)}%`;
export const fmtTime = (s: number) => { const m = Math.floor(s / 60); return `${m}:${String(Math.floor(s % 60)).padStart(2, '0')}`; };

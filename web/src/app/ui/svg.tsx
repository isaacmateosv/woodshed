// Drawn pictures: the neck, tab, pitch curve, chord boxes, the strum grid and the waveform picker.
// Plain SVG from data; every label goes in as text (Preact escapes it), never as markup.

import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { Ref } from 'preact';
import type { Note, Tuning } from '../../engine/types.ts';
import type { Shape } from '../../engine/chordshapes.ts';
import type { StrumPattern } from '../../engine/chordlesson.ts';
import { stringLabels } from '../../engine/fretboard.ts';
import { beatPosition } from '../../engine/rhythm.ts';
import { notePitchAt } from '../../engine/synth.ts';
import { CONTOUR_STEP } from '../../engine/types.ts';

/** Width of an element, kept current with a ResizeObserver. */
export function useWidth<T extends HTMLElement>(): [Ref<T>, number] {
  const ref = useRef<T>(null);
  const [w, setW] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    setW(el.clientWidth);
    const widthObserver = new ResizeObserver(() => setW(el.clientWidth));
    widthObserver.observe(el);
    return () => widthObserver.disconnect();
  }, []);
  return [ref, w];
}

// ---------------------------------------------------------------- fretboard

export interface FretDot {
  s: number;
  f: number;
  label: string;
  kind: 'play' | 'root' | 'ghost' | 'ghostRoot';
  active?: boolean;
}

export function Fretboard({ tuning, dots, lo, hi, title }: { tuning: Tuning; dots: FretDot[]; lo: number; hi: number; title: string }) {
  const S = tuning.strings.length;
  const a = Math.max(1, lo), b = Math.max(a + 3, hi);
  const fw = 44, sh = 26, x0 = a === 1 ? 62 : 40, top = 16;
  const X = (k: number) => x0 + (k - (a - 1)) * fw;
  const cx = (f: number) => (f === 0 ? x0 - 20 : (X(f - 1) + X(f)) / 2);
  const y = (s: number) => top + (S - 1 - s) * sh;
  const W = X(b) + 14, H = y(0) + 36;
  const labels = stringLabels(tuning);
  const frets: number[] = [];
  for (let k = a - 1; k <= b; k++) frets.push(k);
  const inlays: number[] = [];
  for (let f = a; f <= b; f++) if ([3, 5, 7, 9, 0].includes(f % 12) && f > 0) inlays.push(f);
  const order = { ghost: 0, ghostRoot: 1, play: 2, root: 3 } as const;
  const sorted = [...dots].filter(d => (d.f === 0 ? a === 1 : d.f >= a && d.f <= b)).sort((p, q) => order[p.kind] - order[q.kind] || Number(!!p.active) - Number(!!q.active));
  return (
    <div class="neck-wrap">
      <svg class="neck" viewBox={`0 0 ${W} ${H}`} style={{ minWidth: `${W}px`, maxWidth: `${Math.round(W * 1.6)}px` }} role="img" aria-label={title}>
        <defs>
          <linearGradient id="rosewood" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color="#432819" />
            <stop offset="1" stop-color="#2b170e" />
          </linearGradient>
        </defs>
        <rect x={x0} y={top - 13} width={X(b) - x0} height={(S - 1) * sh + 26} rx="3" fill="url(#rosewood)" />
        {inlays.map(f => (f % 12 === 0
          ? [<circle key={f + 'a'} cx={cx(f)} cy={y(0) - sh * 0.5 - (S > 4 ? sh : 0)} r="4" class="inlay" />, <circle key={f + 'b'} cx={cx(f)} cy={y(S - 1) + sh * 0.5 + (S > 4 ? sh : 0)} r="4" class="inlay" />]
          : <circle key={f} cx={cx(f)} cy={(y(0) + y(S - 1)) / 2} r="4" class="inlay" />))}
        {frets.map(k => <line key={k} x1={X(k)} x2={X(k)} y1={top - 13} y2={y(0) + 13} class={k === 0 ? 'nut' : 'fret'} />)}
        {tuning.strings.map((_, s) => (
          <line key={s} x1={a === 1 ? x0 - 34 : x0} x2={X(b)} y1={y(s)} y2={y(s)} class="string" stroke-width={[2, 1.7, 1.4, 1.15, 0.95, 0.8][s] ?? 0.9} />
        ))}
        {labels.map((l, i) => <text key={i} x={a === 1 ? x0 - 40 : x0 - 8} y={y(S - 1 - i) + 4.5} class="lab" text-anchor="end">{l}</text>)}
        {frets.filter(k => k >= a).map(k => <text key={k} x={cx(k)} y={y(0) + 30} class="lab" text-anchor="middle">{k}</text>)}
        {sorted.map((d, i) => {
          const px = cx(d.f), py = y(d.s);
          const cls = `dot k-${d.kind}${d.active ? ' on' : ''}`;
          return (
            <g key={i} class={cls}>
              {d.kind === 'root' || d.kind === 'ghostRoot'
                ? <rect x={px - 11} y={py - 11} width="22" height="22" rx="5" />
                : <circle cx={px} cy={py} r="11" />}
              <text x={px} y={py + 4.5} text-anchor="middle">{d.label}</text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

// ---------------------------------------------------------------- tab

export interface TabRow { label: string; cells: string[]; cls?: string[] }

const BEND_TEXT = (b: number) => (Math.abs(b - 2) < 0.3 ? 'full' : Math.abs(b - 1) < 0.3 ? '½' : Math.abs(b - 3) < 0.3 ? '1½' : Math.abs(b - 4) < 0.3 ? '2' : Math.abs(b - 0.5) < 0.2 ? '¼' : String(Math.round(b * 2) / 4));

export function TabStaff({ notes, tuning, beats, bpb, downbeat, pos, sel, onSel, rows, counts, title }: {
  notes: Note[]; tuning: Tuning; beats: number[]; bpb: number; downbeat: number;
  pos: number | null; sel: number | null; onSel?: (i: number) => void;
  rows: TabRow[]; counts?: { beat: number; text: string }[]; title: string;
}) {
  const wrap = useRef<HTMLDivElement>(null);
  const S = tuning.strings.length;
  const sh = 20, top = 40, x0 = 50, pxb = 78, gap = 32;
  const bp = notes.map(n => beatPosition(n.t, beats));
  const xs: number[] = [];
  bp.forEach((b, i) => { xs.push(i === 0 ? x0 + 18 : Math.max(xs[i - 1] + gap, xs[0] + (b - bp[0]) * pxb)); });
  const xAt = (b: number) => {
    if (!notes.length) return x0;
    if (b <= bp[0]) return xs[0] + (b - bp[0]) * pxb;
    const L = bp.length - 1;
    if (b >= bp[L]) return xs[L] + (b - bp[L]) * pxb;
    let i = 0;
    while (i < L && bp[i + 1] < b) i++;
    const span = bp[i + 1] - bp[i];
    return span > 1e-6 ? xs[i] + ((b - bp[i]) / span) * (xs[i + 1] - xs[i]) : xs[i];
  };
  const last = notes.length ? notes[notes.length - 1] : undefined;
  const endB = last ? beatPosition(last.t + last.d, beats) : 0;
  const W = Math.max(xs.length ? xs[xs.length - 1] + 48 : 200, xAt(Math.min(endB, (bp[bp.length - 1] ?? 0) + 1)) + 24);
  const y = (s: number) => top + (S - 1 - s) * sh;
  const staffBottom = y(0);
  const rowY0 = staffBottom + 26;
  const H = rowY0 + rows.length * 21 + (counts?.length ? 21 : 0) + 4;
  const labels = stringLabels(tuning);
  const b0 = Math.ceil((bp[0] ?? 0) - 0.25), b1 = Math.floor(endB);
  const beatLines: { b: number; bar: boolean }[] = [];
  for (let b = b0; b <= b1; b++) beatLines.push({ b, bar: (((b - downbeat) % bpb) + bpb) % bpb === 0 });
  const playX = pos !== null && notes.length && pos >= notes[0].t - 0.6 && pos <= (last ? last.t + last.d + 0.6 : 0) ? xAt(beatPosition(pos, beats)) : null;
  const active = pos === null ? -1 : notes.findIndex(n => pos >= n.t && pos < n.t + Math.max(n.d, 0.08));

  useEffect(() => {
    const el = wrap.current;
    if (!el || playX === null) return;
    if (playX < el.scrollLeft + 30 || playX > el.scrollLeft + el.clientWidth - 50) el.scrollLeft = Math.max(0, playX - 60);
  }, [playX === null ? -1 : Math.floor(playX / 40)]);

  return (
    <div class="tab-wrap" ref={wrap}>
      <svg class="tab" width={W} height={H} viewBox={`0 0 ${W} ${H}`} role="img" aria-label={title}>
        {beatLines.map(({ b, bar }) => {
          const x = xAt(b);
          return bar
            ? <g key={b}><line x1={x} x2={x} y1={y(S - 1)} y2={staffBottom} class="barline" /><text x={x + 4} y={y(S - 1) - 8} class="barno">{Math.floor((b - downbeat) / bpb) + 1}</text></g>
            : <line key={b} x1={x} x2={x} y1={staffBottom + 4} y2={staffBottom + 10} class="beattick" />;
        })}
        {tuning.strings.map((_, s) => <line key={s} x1={x0} x2={W - 8} y1={y(s)} y2={y(s)} class="tabline" />)}
        {labels.map((l, i) => <text key={i} x={x0 - 10} y={y(S - 1 - i) + 4.5} class="lab" text-anchor="end">{l}</text>)}
        {notes.map((n, i) => {
          if (n.str === undefined || n.fret === undefined) return null;
          const x = xs[i], yy = y(n.str);
          const prev = notes[i - 1];
          const marks = [];
          if (prev && prev.str !== undefined && i > 0 && (n.art === 'hammer' || n.art === 'pull' || n.art === 'tap' || n.art === 'legato')) {
            const px = xs[i - 1], yTop = Math.min(yy, y(prev.str)) - 9;
            marks.push(<path key="slur" d={`M${px + 4} ${yTop} Q${(px + x) / 2} ${yTop - 11} ${x - 4} ${yTop}`} class="slur" />);
            marks.push(<text key="slurt" x={(px + x) / 2} y={yTop - 9} class="tech" text-anchor="middle">{n.art === 'hammer' ? 'h' : n.art === 'pull' ? 'p' : n.art === 'tap' ? 't' : ''}</text>);
          }
          if (prev && prev.str !== undefined && n.art === 'slide') {
            const up = n.p > prev.p, px = xs[i - 1];
            marks.push(<line key="sl" x1={px + 9} x2={x - 9} y1={yy + (up ? 5 : -5)} y2={yy + (up ? -5 : 5)} class="slide" />);
          }
          if (n.slideIn) marks.push(<line key="si" x1={x - 20} x2={x - 10} y1={yy + (n.slideIn === 'below' ? 6 : -6)} y2={yy} class="slide" />);
          if (n.slideOut) marks.push(<line key="so" x1={x + 10} x2={x + 22} y1={yy} y2={yy + (n.slideOut === 'down' ? 7 : -7)} class="slide" />);
          if (n.bend) {
            const tx = x + 16;
            marks.push(<path key="bd" d={`M${x + 9} ${yy - 2} Q${tx} ${yy - 4} ${tx} ${top - 14}`} class="bend" />);
            marks.push(<path key="bh" d={`M${tx - 4} ${top - 9} L${tx} ${top - 16} L${tx + 4} ${top - 9}`} class="bend" />);
            marks.push(<text key="bt" x={tx} y={top - 20} class="tech" text-anchor="middle">{(n.prebend ? 'pb ' : '') + BEND_TEXT(n.bend) + (n.release ? ' rel' : '')}</text>);
          }
          if (n.vib) {
            const vy = n.bend ? top - 30 : Math.min(yy - 14, top - 8);
            let d = `M${x - 6} ${vy}`;
            for (let k = 0; k < 4; k++) d += ` q2.5 -4 5 0 q2.5 4 5 0`;
            marks.push(<path key="vb" d={d} class="vib" />);
          }
          if (n.trem) marks.push(<text key="tr" x={x} y={yy - 13} class="tech" text-anchor="middle">///</text>);
          if (n.dive) marks.push(<text key="dv" x={x + 12} y={yy + 16} class="tech">dv</text>);
          const txt = n.harm ? `<${n.fret}>` : String(n.fret);
          const w = 9 + txt.length * 8.6;
          return (
            <g key={n.id} class={`tn${i === active ? ' on' : ''}${i === sel ? ' sel' : ''}`} onClick={onSel ? () => onSel(i) : undefined}>
              {marks}
              <rect x={x - w / 2} y={yy - 10} width={w} height="20" rx="4" />
              <text x={x} y={yy + 5} text-anchor="middle">{txt}</text>
            </g>
          );
        })}
        {rows.map((r, k) => (
          <g key={r.label}>
            <text x="4" y={rowY0 + k * 21} class="rowlab">{r.label}</text>
            {r.cells.map((c, i) => <text key={i} x={xs[i]} y={rowY0 + k * 21} text-anchor="middle" class={`cell ${r.cls?.[i] ?? ''}`}>{c}</text>)}
          </g>
        ))}
        {counts?.length ? (
          <g>
            <text x="4" y={rowY0 + rows.length * 21} class="rowlab">Count</text>
            {/* a count that falls before the first note would sit on the row label */}
            {counts.filter(c => xAt(c.beat) - 6 >= x0).map(c => <text key={c.beat} x={xAt(c.beat) - 6} y={rowY0 + rows.length * 21} class="cell count">{c.text}</text>)}
          </g>
        ) : null}
        {playX !== null && <line x1={playX} x2={playX} y1={top - 30} y2={H - 4} class="playhead" />}
      </svg>
    </div>
  );
}

// ---------------------------------------------------------------- pitch curve

export function PitchCurve({ notes, pos, scale, nameOf, title }: {
  notes: Note[]; pos: number | null; scale: number[]; nameOf: (p: number) => string; title: string;
}) {
  const [ref, W] = useWidth<HTMLDivElement>();
  if (!notes.length) return <div ref={ref} />;
  const t0 = notes[0].t - 0.05, t1 = notes[notes.length - 1].t + notes[notes.length - 1].d + 0.05;
  const curves = notes.map(n => {
    const pts: [number, number][] = [];
    if (n.cont && n.cont.length > 1) n.cont.forEach((c, k) => pts.push([n.t + k * CONTOUR_STEP, n.p + c]));
    else for (let u = 0; u <= n.d + 1e-6; u += Math.max(0.01, n.d / 40)) pts.push([n.t + u, notePitchAt(n, u, 1)]);
    return pts;
  });
  let lo = Infinity, hi = -Infinity;
  curves.forEach(c => c.forEach(([, p]) => { lo = Math.min(lo, p); hi = Math.max(hi, p); }));
  lo = Math.floor(lo - 1); hi = Math.ceil(hi + 1);
  if (hi - lo < 7) { const m = (hi + lo) / 2; lo = Math.floor(m - 3.5); hi = Math.ceil(m + 3.5); }
  const left = 44, H = Math.min(260, Math.max(140, (hi - lo) * 11 + 30)), w = Math.max(280, W);
  const X = (t: number) => left + ((t - t0) / (t1 - t0)) * (w - left - 8);
  const Y = (p: number) => 10 + ((hi - p) / (hi - lo)) * (H - 26);
  const grid: number[] = [];
  for (let p = Math.ceil(lo); p <= hi; p++) if (scale.includes(((p % 12) + 12) % 12)) grid.push(p);
  const active = pos === null ? -1 : notes.findIndex(n => pos >= n.t && pos < n.t + n.d);
  return (
    <div ref={ref} class="curve-wrap">
      {W > 0 && (
        <svg width={w} height={H} viewBox={`0 0 ${w} ${H}`} role="img" aria-label={title} class="curve">
          {grid.map(p => (
            <g key={p}>
              <line x1={left} x2={w - 8} y1={Y(p)} y2={Y(p)} class={p % 12 === scale[0] ? 'gl root' : 'gl'} />
              <text x={left - 6} y={Y(p) + 4.5} text-anchor="end" class="lab">{nameOf(p)}</text>
            </g>
          ))}
          {curves.map((c, i) => (
            <g key={i} class={i === active ? 'pc on' : 'pc'}>
              <polyline points={c.map(([t, p]) => `${X(t).toFixed(1)},${Y(p).toFixed(1)}`).join(' ')} />
              {notes[i].art === 'pick' || notes[i].art === 'tap' ? <circle cx={X(c[0][0])} cy={Y(c[0][1])} r="3.5" /> : null}
            </g>
          ))}
          {pos !== null && pos >= t0 && pos <= t1 && <line x1={X(pos)} x2={X(pos)} y1="4" y2={H - 12} class="playhead" />}
        </svg>
      )}
    </div>
  );
}

// ---------------------------------------------------------------- chord box

export function ChordBox({ shape, label }: { shape: Shape; label: string }) {
  const S = shape.frets.length;
  const fretted = shape.frets.filter((f): f is number => f !== null && f > 0);
  const maxF = fretted.length ? Math.max(...fretted) : 1, minF = fretted.length ? Math.min(...fretted) : 1;
  const start = maxF <= 4 ? 1 : shape.barre ? shape.barre.fret : minF;
  const rows = Math.max(4, maxF - start + 1);
  const sx = 19, fy = 24, left = 30, top = 30;
  const W = left + (S - 1) * sx + 16, H = top + rows * fy + 8;
  const x = (s: number) => left + s * sx;
  const y = (f: number) => top + (f - start + 0.5) * fy;
  return (
    <svg class="chordbox" viewBox={`0 0 ${W} ${H}`} width={W} height={H} role="img" aria-label={label}>
      {Array.from({ length: rows + 1 }, (_, k) => <line key={k} x1={x(0)} x2={x(S - 1)} y1={top + k * fy} y2={top + k * fy} class={k === 0 && start === 1 ? 'nut' : 'fret'} />)}
      {shape.frets.map((_, s) => <line key={s} x1={x(s)} x2={x(s)} y1={top} y2={top + rows * fy} class="str" />)}
      {start > 1 && <text x={left - 8} y={y(start) + 4.5} text-anchor="end" class="lab">{start}</text>}
      {shape.frets.map((f, s) => (f === null
        ? <text key={s} x={x(s)} y={top - 9} text-anchor="middle" class="lab">×</text>
        : f === 0 ? <circle key={s} cx={x(s)} cy={top - 13} r="5" class="open" /> : null))}
      {shape.barre && <rect x={x(shape.barre.from) - 9} y={y(shape.barre.fret) - 9} width={x(shape.barre.to) - x(shape.barre.from) + 18} height="18" rx="9" class="barre" />}
      {shape.frets.map((f, s) => {
        if (f === null || f === 0) return null;
        if (shape.barre && f === shape.barre.fret && s >= shape.barre.from && s <= shape.barre.to && shape.fingers[s] === 1) return null;
        return (
          <g key={s} class="fing">
            <circle cx={x(s)} cy={y(f)} r="9" />
            {shape.fingers[s] ? <text x={x(s)} y={y(f) + 4.5} text-anchor="middle">{shape.fingers[s]}</text> : null}
          </g>
        );
      })}
    </svg>
  );
}

// ---------------------------------------------------------------- strum grid

export function StrumGrid({ pattern, active }: { pattern: StrumPattern; active: number | null }) {
  const n = pattern.slots.length;
  return (
    <div class="strum" style={{ gridTemplateColumns: `repeat(${n}, minmax(0, 1fr))` }} role="img"
      aria-label={'Strum: ' + pattern.slots.map((s, i) => `${pattern.count[i]} ${s === 'D' ? 'down' : s === 'U' ? 'up' : 'rest'}`).join(', ')}>
      {pattern.slots.map((s, i) => (
        <div key={i} class={`slot${i === active ? ' on' : ''}${i % pattern.perBeat === 0 ? ' beat' : ''}`}>
          <svg viewBox="0 0 24 40" width="24" height="40" aria-hidden="true" style={{ opacity: s ? 0.45 + 0.55 * (pattern.accents[i] ?? 0.6) : 1 }}>
            {s === 'D' && <path d="M12 4 V32 M5 24 L12 33 L19 24" class="arrow" />}
            {s === 'U' && <path d="M12 36 V8 M5 16 L12 7 L19 16" class="arrow" />}
            {!s && <circle cx="12" cy="20" r="2.5" class="rest" />}
          </svg>
          <span>{pattern.count[i]}</span>
        </div>
      ))}
    </div>
  );
}

// ---------------------------------------------------------------- waveform + region

export function Waveform({ peaks, dur, a, b, onChange }: { peaks: number[]; dur: number; a: number; b: number; onChange: (a: number, b: number) => void }) {
  const [ref, W] = useWidth<HTMLDivElement>();
  const drag = useRef<'a' | 'b' | null>(null);
  const H = 72, w = Math.max(200, W);
  const tOf = (clientX: number, el: Element) => {
    const r = el.getBoundingClientRect();
    return Math.max(0, Math.min(dur, ((clientX - r.left) / r.width) * dur));
  };
  const move = (t: number, which: 'a' | 'b') => {
    if (which === 'a') onChange(Math.min(t, b - 1), b);
    else onChange(a, Math.max(t, a + 1));
  };
  return (
    <div ref={ref} class="wave-wrap">
      {W > 0 && (
        <svg width={w} height={H} class="wave" role="img" aria-label="Waveform of the track with the chosen section shaded"
          onPointerDown={e => {
            const t = tOf(e.clientX, e.currentTarget);
            drag.current = Math.abs(t - a) < Math.abs(t - b) ? 'a' : 'b';
            (e.currentTarget as Element).setPointerCapture(e.pointerId);
            move(t, drag.current);
          }}
          onPointerMove={e => { if (drag.current) move(tOf(e.clientX, e.currentTarget), drag.current); }}
          onPointerUp={() => { drag.current = null; }}>
          <rect x={(a / dur) * w} y="0" width={((b - a) / dur) * w} height={H} class="sel" />
          {peaks.map((p, i) => {
            const x = (i / peaks.length) * w, h = Math.max(1, p * (H - 8));
            return <rect key={i} x={x} y={(H - h) / 2} width={Math.max(1, w / peaks.length - 1)} height={h} class={(i / peaks.length) * dur >= a && (i / peaks.length) * dur <= b ? 'pk in' : 'pk'} />;
          })}
          <line x1={(a / dur) * w} x2={(a / dur) * w} y1="0" y2={H} class="edge" />
          <line x1={(b / dur) * w} x2={(b / dur) * w} y1="0" y2={H} class="edge" />
        </svg>
      )}
    </div>
  );
}

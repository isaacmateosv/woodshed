// The player's-eye neck: the fretboard as you see it when you look down at your own guitar.
// The headstock is to the left and farther away, the low string is nearest you (at the bottom),
// and the board tilts away, so the treble side looks narrower. Real fret spacing (12-TET)
// projected with a homography, so straight lines stay straight. No animation, just geometry.
import { useEffect, useState } from 'preact/hooks';
import type { Tuning } from '../../engine/types.ts';
import { stringLabels } from '../../engine/fretboard.ts';
import type { FretDot } from './svg.tsx';

// ---------------------------------------------------------------- the preference

export type NeckView = 'flat' | 'player';
const KEY = 'woodshed.neckview.v1';
let current: NeckView = (() => { try { return localStorage.getItem(KEY) === 'player' ? 'player' : 'flat'; } catch { return 'flat'; } })();
const subs = new Set<(v: NeckView) => void>();
export function setNeckView(v: NeckView) {
  current = v;
  try { localStorage.setItem(KEY, v); } catch { /* storage off */ }
  subs.forEach(f => f(v));
}
export const toggleNeckView = () => setNeckView(current === 'flat' ? 'player' : 'flat');
export function useNeckView(): NeckView {
  const [v, setV] = useState(current);
  useEffect(() => { subs.add(setV); setV(current); return () => { subs.delete(setV); }; }, []);
  return v;
}

// ---------------------------------------------------------------- the geometry

type P = [number, number];
/** Homography from the unit square onto the quad p00 (u=0,v=0), p10, p11, p01 (Heckbert). */
export function squareToQuad(p00: P, p10: P, p11: P, p01: P): (u: number, v: number) => P {
  const [x0, y0] = p00, [x1, y1] = p10, [x2, y2] = p11, [x3, y3] = p01;
  const sx = x0 - x1 + x2 - x3, sy = y0 - y1 + y2 - y3;
  const dx1 = x1 - x2, dx2 = x3 - x2, dy1 = y1 - y2, dy2 = y3 - y2;
  const den = dx1 * dy2 - dx2 * dy1 || 1e-9;
  const g = (sx * dy2 - dx2 * sy) / den, h = (dx1 * sy - sx * dy1) / den;
  const a = x1 - x0 + g * x1, b = x3 - x0 + h * x3, d = y1 - y0 + g * y1, e = y3 - y0 + h * y3;
  return (u, v) => {
    const w = g * u + h * v + 1;
    return [(a * u + b * v + x0) / w, (d * u + e * v + y0) / w];
  };
}

/** Where fret k sits along a string, as a share of the scale length. */
const fretPos = (k: number) => 1 - Math.pow(2, -k / 12);

const W = 660, H = 230;

export function PlayerFretboard({ tuning, dots, lo, hi, title }: { tuning: Tuning; dots: FretDot[]; lo: number; hi: number; title: string }) {
  const S = tuning.strings.length;
  const a = Math.max(1, lo), b = Math.max(a + 3, hi);
  const open = a === 1;
  // the window of the neck in scale-length units; open strings get a little room before the nut
  const u0 = fretPos(a - 1) - (open ? 0.045 : 0.012), u1 = fretPos(b) + 0.006;
  const U = (x: number) => (x - u0) / (u1 - u0);
  // across the board: v = 0 is the bass edge (nearest you), v = 1 the treble edge
  const edge = 0.09;
  const V = (s: number) => edge + (s / Math.max(1, S - 1)) * (1 - 2 * edge);
  // the quad: near/bass edge at the bottom; the far (treble) edge and the headstock end recede
  const proj = squareToQuad([36, 168], [W - 30, 192], [W - 64, 46], [118, 86]);
  const at = (x: number, v: number) => proj(U(x), v);
  // local size at a point, for dots and text: how long a small step across the board projects
  const scaleAt = (x: number, v: number) => {
    const [p, q] = [at(x, v - 0.02), at(x, v + 0.02)];
    return Math.hypot(q[0] - p[0], q[1] - p[1]) / 0.04 / 150;
  };
  const pt = (pts: P[]) => pts.map(p => `${p[0].toFixed(1)},${p[1].toFixed(1)}`).join(' ');

  const frets: number[] = [];
  for (let k = a - 1; k <= b; k++) frets.push(k);
  const inlays = frets.filter(f => f >= a && [3, 5, 7, 9, 0].includes(f % 12) && f > 0);
  const mid = (f: number) => (f === 0 ? fretPos(0) - 0.026 : fretPos(f - 1) + 0.62 * (fretPos(f) - fretPos(f - 1)));
  const board: P[] = [at(u0, 0), at(u1, 0), at(u1, 1), at(u0, 1)];
  // the side of the neck you see from above, below the bass edge
  const side: P[] = [at(u0, 0), at(u1, 0), [at(u1, 0)[0], at(u1, 0)[1] + 16], [at(u0, 0)[0], at(u0, 0)[1] + 11]];
  const labels = stringLabels(tuning);
  const order = { ghost: 0, ghostRoot: 1, play: 2, root: 3 } as const;
  const shown = [...dots].filter(d => (d.f === 0 ? open : d.f >= a && d.f <= b))
    // far dots first, so nearer ones overlap them as they would in life
    .sort((p, q) => q.s - p.s || order[p.kind] - order[q.kind] || Number(!!p.active) - Number(!!q.active));

  return (
    <div class="neck-wrap">
      <svg class="neck neck3d" viewBox={`0 0 ${W} ${H}`} role="img" aria-label={`${title}, seen from the player's eye`}>
        <defs>
          <linearGradient id="rosewood3d" x1="0" y1="1" x2="0" y2="0">
            <stop offset="0" stop-color="#4a2c1b" />
            <stop offset="1" stop-color="#24130b" />
          </linearGradient>
        </defs>
        <polygon points={pt(side)} class="neck-side" />
        <polygon points={pt(board)} fill="url(#rosewood3d)" />
        {inlays.map(f => {
          const x = mid(f) - 0.12 * (fretPos(f) - fretPos(f - 1));
          const vs = f % 12 === 0 ? [0.3, 0.7] : [0.5];
          return vs.map(v => {
            const [cx, cy] = at(x, v), k = scaleAt(x, v);
            return <ellipse key={`${f}-${v}`} cx={cx} cy={cy} rx={6 * k + 2} ry={3.2 * k + 1} class="inlay" />;
          });
        })}
        {frets.map(k => {
          const [p, q] = [at(fretPos(k), 0), at(fretPos(k), 1)];
          return <line key={k} x1={p[0]} y1={p[1]} x2={q[0]} y2={q[1]} class={k === 0 ? 'nut' : 'fret'} />;
        })}
        {tuning.strings.map((_, s) => {
          const [p, q] = [at(u0, V(s)), at(u1, V(s))];
          return <line key={s} x1={p[0]} y1={p[1]} x2={q[0]} y2={q[1]} class="string" stroke-width={([2.2, 1.9, 1.6, 1.3, 1.05, 0.9][s] ?? 1) * (0.7 + 0.5 * scaleAt(u1, V(s)))} />;
        })}
        {labels.map((l, i) => {
          const s = S - 1 - i, [x, y] = at(u0, V(s));
          return <text key={i} x={x - 8} y={y + 4} class="lab" text-anchor="end">{l}</text>;
        })}
        {frets.filter(k => k >= a).map(k => {
          const [x, y] = at(mid(k), 0);
          return <text key={k} x={x} y={y + 30} class="lab" text-anchor="middle">{k}</text>;
        })}
        {shown.map((d, i) => {
          const x = mid(d.f), v = V(d.s), [cx, cy] = at(x, v), k = scaleAt(x, v);
          const r = 12 * (0.62 + 0.5 * k) + 2;
          const cls = `dot k-${d.kind}${d.active ? ' on' : ''}`;
          return (
            <g key={i} class={cls}>
              {d.kind === 'root' || d.kind === 'ghostRoot'
                ? <rect x={cx - r} y={cy - r * 0.72} width={r * 2} height={r * 1.44} rx={r * 0.4} />
                : <ellipse cx={cx} cy={cy} rx={r} ry={r * 0.72} />}
              <text x={cx} y={cy + r * 0.38} text-anchor="middle" style={{ fontSize: `${Math.max(9, r * 1.05).toFixed(1)}px` }}>{d.label}</text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

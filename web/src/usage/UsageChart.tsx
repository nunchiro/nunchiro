// Responsive 1:1 SVG chart (Trend & Bars) + Range Detail Strip for Settings > Usage.
// Measures container width with ResizeObserver so viewBox matches pixel width 1:1 (zero stretched text).
import { useEffect, useRef, useState } from 'react';
import type { Key } from '../i18n';
import type { ChartKind, Days, ProviderId, SeriesPoint } from './UsageDetail';

type T = (key: Key, args?: Record<string, string | number>) => string;

const CHART_H = 196;

export function niceScale(maxVal: number, isCost: boolean) {
  if (isCost) {
    if (maxVal <= 0) return { step: 0.25, max: 1 };
    const raw = maxVal * 1.15;
    for (const s of [0.05, 0.1, 0.25, 0.5]) {
      if (s * 4 >= raw) return { step: s, max: s * 4 };
    }
    const stepRaw = raw / 4;
    const mag = Math.pow(10, Math.floor(Math.log10(stepRaw)));
    const norm = stepRaw / mag;
    const niceStep = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
    return { step: niceStep, max: niceStep * 4 };
  }
  const raw = Math.max(maxVal * 1.15, 4e5);
  const stepRaw = raw / 4;
  const mag = Math.pow(10, Math.floor(Math.log10(stepRaw)));
  const norm = stepRaw / mag;
  const niceStep = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
  return { step: niceStep, max: niceStep * 4 };
}

function fmtAxisUsd(v: number, step: number) {
  if (step < 1) return `$${v.toFixed(2)}`;
  if (v === 0) return '$0';
  return Number.isInteger(v) ? `$${v}` : `$${v.toFixed(2)}`;
}

export function fmtUsd(n: number) {
  if (n === 0) return '$0.00';
  return n < 0.01 ? '<$0.01' : `$${n.toFixed(2)}`;
}

export function fmtTok(n: number) {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1).replace(/\.0$/, '')}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(1).replace(/\.0$/, '')}M`;
  if (n >= 1e4) return `${Math.round(n / 1e3)}k`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(1).replace(/\.0$/, '')}k`;
  return `${Math.round(n)}`;
}

function activeVal(s: SeriesPoint, spot: ProviderId | null) {
  if (spot === 'claude') return s.c;
  if (spot === 'codex') return s.x;
  if (spot === 'antigravity') return s.a;
  return s.total;
}

function smoothPath(pts: [number, number][]) {
  if (pts.length < 2) return '';
  let d = `M ${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
  for (let i = 0; i < pts.length - 1; i++) {
    const [x0, y0] = pts[i];
    const [x1, y1] = pts[i + 1];
    const cx = ((x0 + x1) / 2).toFixed(1);
    d += ` C ${cx} ${y0.toFixed(1)}, ${cx} ${y1.toFixed(1)}, ${x1.toFixed(1)} ${y1.toFixed(1)}`;
  }
  return d;
}

function areaBetween(topPts: [number, number][], botPts: [number, number][]) {
  if (topPts.length < 2) return '';
  const rev = [...botPts].reverse();
  let back = ` L ${rev[0][0].toFixed(1)} ${rev[0][1].toFixed(1)}`;
  for (let i = 0; i < rev.length - 1; i++) {
    const [x0, y0] = rev[i];
    const [x1, y1] = rev[i + 1];
    const cx = ((x0 + x1) / 2).toFixed(1);
    back += ` C ${cx} ${y0.toFixed(1)}, ${cx} ${y1.toFixed(1)}, ${x1.toFixed(1)} ${y1.toFixed(1)}`;
  }
  return `${smoothPath(topPts)}${back} Z`;
}

function xLabelIndices(days: Days, n: number, narrow: boolean): number[] {
  if (n <= 1) return n === 1 ? [0] : [];
  if (days === '1') {
    const base = narrow ? [0, 6, 12, 18, n - 1] : [0, 3, 6, 9, 12, 15, 18, 21, n - 1];
    return [...new Set(base.filter((i) => i >= 0 && i < n))];
  }
  if (days === '7') return Array.from({ length: n }, (_, i) => i);
  if (days === '30') {
    const base = narrow ? [0, 7, 14, 21, n - 1] : [0, 5, 10, 15, 20, 25, n - 1];
    return [...new Set(base.filter((i) => i >= 0 && i < n))];
  }
  const base = narrow ? [0, 4, 8, n - 1] : [0, 2, 4, 6, 8, 10, n - 1];
  return [...new Set(base.filter((i) => i >= 0 && i < n))];
}

const spotVar = (p: ProviderId, kind: 'base' | 'bright' | 'soft' | 'spot') => {
  const key = p === 'antigravity' ? 'agy' : p;
  return kind === 'base' ? `var(--u-${key})` : `var(--u-${key}-${kind})`;
};

export function UsageChart({
  t,
  series,
  days,
  isCost,
  chart,
  spot,
}: {
  t: T;
  series: SeriesPoint[];
  days: Days;
  isCost: boolean;
  chart: ChartKind;
  spot: ProviderId | null;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(640);
  const [hovered, setHovered] = useState<number | null>(null);

  useEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    const measure = () => setWidth(Math.max(160, Math.round(el.clientWidth || 640)));
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => {
    setHovered(null);
  }, [days, chart, isCost, series.length]);

  const f = isCost ? fmtUsd : fmtTok;
  const fmtSplit = (val: number, split: { tokens: number; cost_micro: number; unpriced: number }) => {
    if (!isCost) return fmtTok(val);
    if (split.tokens > 0 && split.unpriced >= split.tokens) return '—';
    if (split.tokens > 0 && split.unpriced > 0) return `≥${fmtUsd(split.cost_micro / 1e6)}`;
    return fmtUsd(val);
  };
  const n = series.length;
  const W = width;
  const H = CHART_H;
  const narrow = W < 440;
  const padL = narrow ? 40 : 46;
  const padR = 10;
  const padT = 18;
  const padB = 28;
  const plotW = Math.max(120, W - padL - padR);
  const plotH = H - padT - padB;

  const maxSeriesTotal = n > 0 ? Math.max(...series.map((s) => s.total)) : 0;
  const { step: yStep, max: maxV } = niceScale(maxSeriesTotal, isCost);
  const yAt = (v: number) => padT + plotH - (v / maxV) * plotH;
  const slotW = plotW / Math.max(n, 1);
  const xAt = (i: number) =>
    chart === 'trend'
      ? padL + (n <= 1 ? plotW / 2 : (i / (n - 1)) * plotW)
      : padL + i * slotW + slotW / 2;

  const vals = series.map((s) => activeVal(s, spot));
  const avgV = n > 0 ? vals.reduce((a, b) => a + b, 0) / n : 0;
  const avgY = yAt(avgV);
  const avgLbl = `${t('usage.v5.avg').toLowerCase()} ${f(avgV)}`;
  const avgPillW = Math.max(54, avgLbl.length * 6.2 + 12);

  let peakI = 0;
  vals.forEach((v, i) => {
    if (v > vals[peakI]) peakI = i;
  });
  const peakS = series[peakI];
  const peakColor = spot ? spotVar(spot, 'bright') : 'var(--u-accent)';
  const labelIndices = xLabelIndices(days, n, narrow);
  const labelSet = new Set(labelIndices);

  const unit = days === '1' ? t('usage.v5.unitHour') : days === '90' ? t('usage.v5.unitWeek') : t('usage.v5.unitDay');
  const countText =
    days === '1'
      ? t('usage.v5.countHours', { n })
      : days === '90'
        ? t('usage.v5.countWeeks', { n })
        : t('usage.v5.countDays', { n });

  // Trend geometry
  const basePts: [number, number][] = series.map((_, i) => [xAt(i), padT + plotH]);
  const ptsC: [number, number][] = series.map((s, i) => [xAt(i), yAt(s.c)]);
  const ptsCX: [number, number][] = series.map((s, i) => [xAt(i), yAt(s.c + s.x)]);
  const ptsAll: [number, number][] = series.map((s, i) => [xAt(i), yAt(s.total)]);
  // A spotlit provider's line and dots are its own values, not its place in the stack.
  const activePts: [number, number][] = spot ? series.map((s, i) => [xAt(i), yAt(activeVal(s, spot))]) : ptsAll;

  const trendFill = (p: ProviderId) => (spot === p ? spotVar(p, 'spot') : spotVar(p, 'soft'));
  const trendOp = (p: ProviderId) => (!spot ? 1 : spot === p ? 1 : 0.18);
  const barOp = (p: ProviderId) => (!spot ? 0.9 : spot === p ? 1 : 0.16);
  const barCol = (p: ProviderId) => (spot === p ? spotVar(p, 'bright') : spotVar(p, 'base'));
  const dotR = days === '7' ? 3 : days === '90' ? 2.6 : 1.7;

  const gap = n <= 7 ? (narrow ? 10 : 20) : n <= 14 ? (narrow ? 6 : 12) : narrow ? 2.5 : 4;
  const barW = Math.max(4, slotW - gap);
  const hitW = chart === 'trend' ? plotW / Math.max(n - 1, 1) : slotW;

  const peakX = n > 0 ? (chart === 'trend' ? activePts[peakI][0] : xAt(peakI)) : padL;
  const peakY = n > 0 ? (chart === 'trend' ? activePts[peakI][1] : yAt(series[peakI].total)) : padT + plotH;
  const peakAnchor = peakX > W * 0.72 ? 'end' : peakX < W * 0.28 ? 'start' : 'middle';
  const peakDx = chart === 'trend' ? (peakAnchor === 'end' ? -7 : peakAnchor === 'start' ? 7 : 0) : 0;

  const hovPt = hovered !== null ? series[hovered] : null;
  const hovX = hovered !== null ? xAt(hovered) : 0;
  const hovY = hovered !== null ? (chart === 'trend' ? activePts[hovered][1] : yAt(series[hovered].total)) : 0;

  return (
    <>
      <div className="u5-detail-strip" data-detail-strip>
        {hovPt ? (
          <>
            <div className="u5-cds-left">
              <span className="u5-cds-item">
                <b>{hovPt.wd ? `${hovPt.wd}, ${hovPt.d}` : hovPt.d}</b>
              </span>
              <span className="u5-cds-item">
                {t('usage.v5.colTotal')} <b>{fmtSplit(hovPt.total, hovPt.totSplit)}</b>
              </span>
            </div>
            <div className="u5-cds-right">
              <span className="u5-cds-item">
                <i className="u5-cds-dot claude" />
                {fmtSplit(hovPt.c, hovPt.cSplit)}
              </span>
              <span className="u5-cds-item">
                <i className="u5-cds-dot codex" />
                {fmtSplit(hovPt.x, hovPt.xSplit)}
              </span>
              <span className="u5-cds-item">
                <i className="u5-cds-dot agy" />
                {fmtSplit(hovPt.a, hovPt.aSplit)}
              </span>
            </div>
          </>
        ) : (
          <>
            <div className="u5-cds-left">
              <span className="u5-cds-item">
                <i className="u5-cds-dot" style={{ background: peakColor }} />
                {t('usage.v5.peak')} <b>{f(vals[peakI] ?? 0)}</b>
                {peakS ? ` (${peakS.short})` : ''}
              </span>
              <span className="u5-cds-item">
                <i className="u5-cds-dash" />
                {t('usage.v5.avg')}{' '}
                <b>
                  {f(avgV)}
                  {unit}
                </b>
              </span>
            </div>
            <div className="u5-cds-right">
              {days === '30' ? (
                <span className="u5-cds-item">
                  <i className="u5-cds-wknd" />
                  {t('usage.v5.weekend')}
                </span>
              ) : (
                <span className="u5-cds-item">{countText}</span>
              )}
            </div>
          </>
        )}
      </div>

      <div className="u5-chart-box" ref={boxRef}>
        <svg
          className="u5-chart-svg"
          viewBox={`0 0 ${W} ${H}`}
          role="img"
          aria-label={isCost ? t('usage.v5.tabCost') : t('usage.v5.tabTokens')}
          onMouseLeave={() => setHovered(null)}
        >
          <defs>
            <filter id="u5-spot-glow" x="-10%" y="-30%" width="120%" height="160%">
              <feGaussianBlur stdDeviation="2.2" result="b" />
              <feMerge>
                <feMergeNode in="b" />
                <feMergeNode in="SourceGraphic" />
              </feMerge>
            </filter>
          </defs>

          {/* 1) Weekend shading bands on 30d */}
          {days === '30' &&
            series.map((s, i) => {
              if (!s.wknd) return null;
              const bw = chart === 'trend' ? plotW / Math.max(n - 1, 1) : slotW;
              const bx = Math.max(padL, xAt(i) - bw / 2);
              const rw = Math.min(padL + plotW - bx, bw);
              return <rect key={`wk-${i}`} x={bx} y={padT} width={rw} height={plotH} className="u5-wknd-band" />;
            })}

          {/* 2) 5 even Y-axis gridlines */}
          {[0, 1, 2, 3, 4].map((k) => {
            const val = yStep * k;
            const y = yAt(val);
            const lbl = isCost ? fmtAxisUsd(val, yStep) : val === 0 ? '0' : fmtTok(val);
            return (
              <g key={`y-${k}`}>
                <line
                  x1={padL}
                  y1={y}
                  x2={W - padR}
                  y2={y}
                  className="u5-grid-line"
                  strokeDasharray={k === 0 ? undefined : '2 3'}
                />
                <text x={padL - 6} y={y + 3.5} textAnchor="end" className="u5-axis-lbl">
                  {lbl}
                </text>
              </g>
            );
          })}

          {/* 3) Vertical period guides at major X intervals */}
          {labelIndices.map((i) =>
            i > 0 && i < n - 1 ? (
              <line
                key={`xg-${i}`}
                x1={xAt(i)}
                y1={padT}
                x2={xAt(i)}
                y2={padT + plotH}
                className="u5-grid-line"
                strokeDasharray="2 4"
              />
            ) : null,
          )}

          {/* 4) Series geometry: Trend vs Bars */}
          {n > 0 && chart === 'trend' && (
            <g>
              <path d={areaBetween(ptsC, basePts)} fill={trendFill('claude')} opacity={trendOp('claude')} />
              <path d={areaBetween(ptsCX, ptsC)} fill={trendFill('codex')} opacity={trendOp('codex')} />
              <path d={areaBetween(ptsAll, ptsCX)} fill={trendFill('antigravity')} opacity={trendOp('antigravity')} />
              <path
                d={smoothPath(ptsAll)}
                fill="none"
                stroke="var(--text)"
                strokeOpacity={spot ? 0.24 : 0.72}
                strokeWidth={1.5}
              />
              {spot && (
                <path
                  d={smoothPath(activePts)}
                  fill="none"
                  stroke={spotVar(spot, 'bright')}
                  strokeWidth={2.2}
                  filter="url(#u5-spot-glow)"
                />
              )}
              {activePts.map(([dx, dy], i) =>
                i === peakI ? null : (
                  <circle
                    key={`d-${i}`}
                    cx={dx}
                    cy={dy}
                    r={dotR}
                    fill={spot ? peakColor : 'var(--text)'}
                    fillOpacity={days === '30' ? 0.45 : 0.75}
                  />
                ),
              )}
              <circle cx={peakX} cy={peakY} r={4} fill={peakColor} stroke="var(--panel)" strokeWidth={1.6} />
              <text
                x={peakX + peakDx}
                y={Math.max(11, peakY - 7)}
                textAnchor={peakAnchor}
                fill={peakColor}
                className="u5-peak-lbl"
              >
                {f(vals[peakI])} · {peakS.short}
              </text>
            </g>
          )}

          {n > 0 && chart === 'bars' && (
            <g>
              {series.map((s, i) => {
                const x = xAt(i) - barW / 2;
                const hC = (s.c / maxV) * plotH;
                const hX = (s.x / maxV) * plotH;
                const hA = (s.a / maxV) * plotH;
                const yC = padT + plotH - hC;
                const yX = yC - hX;
                const yA = yX - hA;
                return (
                  <g key={`b-${i}`}>
                    {hC > 0 && <rect className="u5-bar" x={x} y={yC} width={barW} height={hC} rx={1.8} fill={barCol('claude')} opacity={barOp('claude')} />}
                    {hX > 0 && <rect className="u5-bar" x={x} y={yX} width={barW} height={hX} rx={1.8} fill={barCol('codex')} opacity={barOp('codex')} />}
                    {hA > 0 && <rect className="u5-bar" x={x} y={yA} width={barW} height={hA} rx={1.8} fill={barCol('antigravity')} opacity={barOp('antigravity')} />}
                  </g>
                );
              })}
              <text
                x={peakX}
                y={Math.max(11, peakY - 5)}
                textAnchor={peakAnchor}
                fill={peakColor}
                className="u5-peak-lbl"
              >
                {f(vals[peakI])} · {peakS.short}
              </text>
            </g>
          )}

          {/* 5) Average reference line + left pill (painted after series geometry so bars never cover the label) */}
          {n > 0 && (
            <g className="u5-avg-group" pointerEvents="none">
              <line
                x1={padL}
                y1={avgY}
                x2={W - padR}
                y2={avgY}
                className="u5-avg-line"
                strokeDasharray="4 3"
              />
              <rect x={padL + 3} y={Math.max(2, avgY - 14)} width={avgPillW} height={13} rx={3} className="u5-avg-pill" />
              <text x={padL + 8} y={Math.max(11.5, avgY - 4.5)} textAnchor="start" className="u5-avg-lbl">
                {avgLbl}
              </text>
            </g>
          )}

          {/* 6) Minor & major X ticks + labels */}
          {series.map((_, i) => {
            const x = xAt(i);
            const isMajor = labelSet.has(i);
            return (
              <line
                key={`tk-${i}`}
                x1={x}
                y1={padT + plotH}
                x2={x}
                y2={padT + plotH + (isMajor ? 5 : 2.5)}
                className={isMajor ? 'u5-tick-major' : 'u5-tick-minor'}
              />
            );
          })}
          {labelIndices.map((idx) => {
            const anchor = idx === 0 ? 'start' : idx === n - 1 ? 'end' : 'middle';
            const txt = narrow && days === '7' && series[idx].wd ? series[idx].wd : series[idx].short;
            return (
              <text key={`xl-${idx}`} x={xAt(idx)} y={H - 6} textAnchor={anchor} className="u5-axis-lbl">
                {txt}
              </text>
            );
          })}

          {/* 7) Hover guide + dot */}
          {hovered !== null && (
            <g>
              <line x1={hovX} y1={padT} x2={hovX} y2={padT + plotH} className="u5-hover-line" strokeDasharray="2 2" />
              <circle cx={hovX} cy={hovY} r={4} fill={peakColor} stroke="var(--panel)" strokeWidth={1.6} />
            </g>
          )}

          {/* 8) Interactive hit columns */}
          {series.map((_, i) => {
            const x = Math.max(padL, xAt(i) - hitW / 2);
            const rw = Math.min(padL + plotW - x, hitW);
            return (
              <rect
                key={`hit-${i}`}
                className="u5-hit"
                x={x}
                y={padT}
                width={Math.max(1, rw)}
                height={plotH}
                fill="transparent"
                onMouseEnter={() => setHovered(i)}
                onPointerDown={() => setHovered(i)}
              />
            );
          })}
        </svg>

        {hovPt && (
          <div className="u5-chart-tip" role="status">
            <div className="u5-tip-date">{hovPt.wd ? `${hovPt.wd}, ${hovPt.d}` : hovPt.d}</div>
            <div className="u5-tip-total">{fmtSplit(hovPt.total, hovPt.totSplit)}</div>
            <div className={`u5-tip-row${spot === 'claude' ? ' spot' : ''}`}>
              <span>Claude</span>
              <span>{fmtSplit(hovPt.c, hovPt.cSplit)}</span>
            </div>
            <div className={`u5-tip-row${spot === 'codex' ? ' spot' : ''}`}>
              <span>Codex</span>
              <span>{fmtSplit(hovPt.x, hovPt.xSplit)}</span>
            </div>
            <div className={`u5-tip-row${spot === 'antigravity' ? ' spot' : ''}`}>
              <span>Antigravity</span>
              <span>{fmtSplit(hovPt.a, hovPt.aSplit)}</span>
            </div>
          </div>
        )}
      </div>
    </>
  );
}

// The chart of Cost and Tokens (Trend and Bars), drawn 1:1 in the width of its box, with each value by pointer and by key.
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from 'react';
import type { Key } from '../i18n';
import { PROVIDERS, formatCell, type ChartKind, type Days, type ProviderId, type SeriesPoint, type SplitTotals } from './UsageDetail';
import { averageOf } from './usageNumbers';

type T = (key: Key, args?: Record<string, string | number>) => string;
type Point = [number, number];

const H = 216;
const TOP = 22;
const PLOT_H = H - TOP - 26;
const TIP_W = 184;

/** At least four steps for small values; the top step is the first one above the highest value. */
function scaleOf(high: number, isCost: boolean) {
  const raw = Math.max(high * 1.1, isCost ? 0.2 : 4e5) / 4;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const norm = raw / mag;
  const step = (norm <= 1 ? 1 : norm <= 2 ? 2 : norm <= 2.5 ? 2.5 : norm <= 5 ? 5 : 10) * mag;
  return { step, steps: Math.ceil((high * 1.08) / step) || 1 };
}

const fmtAxisUsd = (v: number) => (Math.abs(v - Math.round(v)) < 1e-9 ? `$${Math.round(v)}` : `$${v.toFixed(2)}`);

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

const curve = (pts: Point[]) =>
  pts
    .map(([x, y], i) => {
      if (i === 0) return `${x.toFixed(1)} ${y.toFixed(1)}`;
      const [x0, y0] = pts[i - 1]!;
      const mid = ((x0 + x) / 2).toFixed(1);
      return `C${mid} ${y0.toFixed(1)} ${mid} ${y.toFixed(1)} ${x.toFixed(1)} ${y.toFixed(1)}`;
    })
    .join(' ');
const area = (top: Point[], bottom: Point[]) => `M${curve(top)} L${curve([...bottom].reverse())}Z`;

const color = (p: ProviderId) => `var(--u-${p === 'antigravity' ? 'agy' : p})`;
const soft = (p: ProviderId) => `color-mix(in srgb, ${color(p)} 42%, var(--panel))`;

let ruler: CanvasRenderingContext2D | null = null;
function textWidth(text: string, font: string, bold = false) {
  ruler ??= document.createElement('canvas').getContext('2d');
  if (!ruler) return text.length * 7;
  ruler.font = `${bold ? 600 : 400} ${font}`;
  return ruler.measureText(text).width;
}

type Tick = { from: number; to: number; at: number; text: string };
/** The last label always stands; the others follow from the first one, each only when 14 px stay free on both sides. */
function placeTicks(names: string[], gap: number, x: (i: number) => number, inside: [number, number] | null, font: string): Tick[] {
  const at = (i: number): Tick => {
    const w = textWidth(names[i]!, font);
    const c = inside ? Math.max(inside[0] + w / 2, Math.min(inside[1] - w / 2, x(i))) : x(i);
    return { from: c - w / 2, to: c + w / 2, at: c, text: names[i]! };
  };
  const last = at(names.length - 1);
  const out: Tick[] = [];
  for (let i = 0; i < names.length - 1; i += gap) {
    const tick = at(i);
    if (tick.to + 14 <= last.from && (out.length === 0 || tick.from >= out[out.length - 1]!.to + 14)) out.push(tick);
  }
  return [...out, last];
}

export function UsageChart({ t, series, days, isCost, chart, spot, title, range, lower = false }: {
  t: T;
  series: SeriesPoint[];
  days: Days;
  isCost: boolean;
  chart: ChartKind;
  spot: ProviderId | null;
  title: string;
  range: string;
  /** The points leave numbers out: the average is only a lower limit, and no point is surely the highest one. */
  lower?: boolean;
}) {
  const boxRef = useRef<HTMLDivElement>(null);
  const [{ width, font }, setBox] = useState({ width: 640, font: '11px sans-serif' });
  const [cur, setCur] = useState<number | null>(null);

  useEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    const measure = () => {
      const css = getComputedStyle(el);
      setBox({ width: Math.max(280, Math.round(el.clientWidth || 640)), font: `${css.fontSize} ${css.fontFamily}` });
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useEffect(() => setCur(null), [days, chart, isCost, series.length]);

  const n = series.length;
  if (n === 0) return <div className="u5-chart-box" ref={boxRef} />;

  const bars = chart === 'bars';
  const splitOf = (s: SeriesPoint, p: ProviderId | null): SplitTotals => (p === 'claude' ? s.cSplit : p === 'codex' ? s.xSplit : p === 'antigravity' ? s.aSplit : s.totSplit);
  const valueOf = (s: SeriesPoint, p: ProviderId | null) => (p === 'claude' ? s.c : p === 'codex' ? s.x : p === 'antigravity' ? s.a : s.total);
  const show = (s: SeriesPoint, p: ProviderId | null) => formatCell(valueOf(s, p), splitOf(s, p), isCost, t).text;
  const own = series.map((s) => valueOf(s, spot));
  const used = series.some((s) => splitOf(s, spot).tokens > 0);

  const priced = averageOf(series, own, spot, isCost);
  const avg = { ...priced, exact: priced.exact && !lower };
  const unit = t(days === '1' ? 'usage.v5.unitHour' : days === '90' ? 'usage.v5.unitWeek' : 'usage.v5.unitDay');
  const avgText = avg.value === null ? '—' : `${avg.exact ? '' : '≥'}${(isCost ? fmtUsd : fmtTok)(avg.value)}${unit}`;
  const avgTitle = priced.exact ? undefined : t('usage.v4.costSome');
  const high = Math.max(...own);
  const peakI = own.indexOf(high);
  const peak = used && avg.exact && high > 0 ? `${show(series[peakI]!, spot)} · ${days === '1' ? series[peakI]!.short : series[peakI]!.d}` : null;

  const { step, steps } = scaleOf(Math.max(...series.map((s) => s.total)), isCost);
  const marks = Array.from({ length: steps + 1 }, (_, i) => ({ v: step * i, text: isCost ? fmtAxisUsd(step * i) : i === 0 ? '0' : fmtTok(step * i) }));
  const left = Math.max(40, Math.ceil(Math.max(...marks.map((m) => textWidth(m.text, font)))) + 10);
  const right = Math.ceil(Math.max(used ? textWidth(avgText, font, true) : 0, textWidth(t('usage.v5.avg'), font), 40)) + 12;
  const plotW = Math.max(80, width - left - right);
  const end = left + plotW;
  const base = TOP + PLOT_H;
  const slot = bars ? plotW / n : plotW / Math.max(1, n - 1);
  const x = (i: number) => (bars ? left + slot * (i + 0.5) : n === 1 ? left + plotW / 2 : left + slot * i);
  const y = (v: number) => base - (v / (step * steps)) * PLOT_H;
  const line = (vals: number[]): Point[] => vals.map((v, i) => [x(i), y(v)]);
  const zero = line(own.map(() => 0));

  // One band for each weekend: two bands side by side show a seam.
  const weekends: [number, number][] = [];
  series.forEach((s, i) => {
    if (!s.wknd) return;
    const from = Math.max(left, x(i) - slot / 2);
    const to = Math.min(end, x(i) + slot / 2);
    if (i > 0 && series[i - 1]!.wknd) weekends[weekends.length - 1]![1] = to;
    else weekends.push([from, to]);
  });

  const shape = (): ReactNode => {
    if (bars) {
      const w = Math.max(3, Math.min(48, slot * (n > 14 ? 0.7 : 0.6)));
      return series.map((s, i) => {
        const parts: [number, string][] = spot ? [[own[i]!, color(spot)], [s.total - own[i]!, 'var(--u-rest)']] : PROVIDERS.map((p) => [valueOf(s, p.id), color(p.id)]);
        let sum = 0;
        return parts.map(([v, fill], k) => {
          if (v <= 0) return null;
          const under = sum;
          sum += v;
          const h = (v / (step * steps)) * PLOT_H;
          return <rect key={`${i}-${k}`} className="u5-bar" x={x(i) - w / 2} y={y(sum)} width={w} height={Math.max(0.5, h - (under > 0 ? 1 : 0))} rx={1.5} fill={fill} />;
        });
      });
    }
    if (spot) {
      const all = line(series.map((s) => s.total));
      const mine = line(own);
      return (
        <>
          <path d={area(all, zero)} className="u5-rest-area" />
          <path d={`M${curve(all)}`} fill="none" className="u5-rest-line" />
          {used && <path d={area(mine, zero)} fill={soft(spot)} />}
          {used && <path d={`M${curve(mine)}`} fill="none" stroke={color(spot)} strokeWidth={2} />}
        </>
      );
    }
    const tops = [line(series.map((s) => s.c)), line(series.map((s) => s.c + s.x)), line(series.map((s) => s.total))];
    // Lines after the areas, the lowest one last: where a provider has nothing, the line of the one below stays visible.
    return (
      <>
        {PROVIDERS.map((p, i) => <path key={p.id} d={area(tops[i]!, i === 0 ? zero : tops[i - 1]!)} fill={soft(p.id)} />)}
        {PROVIDERS.map((p, i) => <path key={p.id} d={`M${curve(tops[i]!)}`} fill="none" stroke={color(p.id)} strokeWidth={1.5} />).reverse()}
      </>
    );
  };

  const every = days === '1' ? 3 : days === '7' ? 1 : days === '30' ? 5 : 2;
  const tries: [string[], number][] =
    days === '7'
      ? [[series.map((s) => s.short), 1], [series.map((s) => s.wd ?? s.short), 1]]
      : [every, every + (days === '30' ? 2 : every), every * 3, every * 4].map((gap) => [series.map((s) => s.short), gap]);
  let ticks: Tick[] = [];
  for (const [names, gap] of tries) {
    ticks = placeTicks(names, gap, x, bars ? null : [left, end], font);
    // Even steps first: a wider step before a label is dropped in the middle.
    if (ticks.length >= Math.ceil((n - 1) / gap)) break;
  }

  const spotName = PROVIDERS.find((p) => p.id === spot)?.name;
  const peakText = peak && `${spotName && bars ? `${spotName} ` : ''}${peak}`;
  const peakHalf = peakText ? textWidth(peakText, font, true) / 2 : 0;
  const facts = !used || avg.value === null ? '' : peak ? t('usage.cost.chartFacts', { peak, avg: avgText }) : t('usage.cost.chartAvg', { avg: avgText });
  const avgY = Math.min(y(avg.value ?? 0), base - 14);

  const near = (e: PointerEvent<SVGSVGElement>) => {
    const at = e.clientX - e.currentTarget.getBoundingClientRect().left - left;
    setCur(Math.max(0, Math.min(n - 1, bars ? Math.floor(at / slot) : Math.round(at / slot))));
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === 'Escape' && cur !== null) {
      e.preventDefault();
      e.stopPropagation(); // the first Escape closes the value, the next one belongs to the page
      return setCur(null);
    }
    const to = { ArrowLeft: (cur ?? n) - 1, ArrowRight: (cur ?? -1) + 1, Home: 0, End: n - 1 }[e.key];
    if (to === undefined || e.metaKey || e.ctrlKey || e.altKey) return;
    e.preventDefault();
    setCur(Math.max(0, Math.min(n - 1, to)));
  };

  // A new range can be shorter than the old one, and the value is closed only after the first paint.
  const point = cur === null ? undefined : series[cur];
  return (
    <div className="u5-chart-box" ref={boxRef}>
      <svg
        className="u5-chart-svg"
        viewBox={`0 0 ${width} ${H}`}
        role="group"
        tabIndex={0}
        aria-label={t('usage.cost.chartAria', { title: spotName ? `${title}, ${spotName}` : title, range, facts })}
        onPointerMove={near}
        onPointerDown={near}
        onPointerLeave={() => setCur(null)}
        onBlur={() => setCur(null)}
        onKeyDown={onKey}
      >
        {weekends.map(([from, to]) => <rect key={from} x={from} y={TOP} width={to - from} height={PLOT_H} className="u5-wknd-band" />)}
        {marks.map((m, i) => (
          <g key={m.text}>
            <line x1={left} x2={end} y1={y(m.v)} y2={y(m.v)} className={i === 0 ? 'u5-base-line' : 'u5-grid-line'} />
            <text x={left - 8} y={y(m.v) + 4} textAnchor="end" className="u5-axis-lbl">{m.text}</text>
          </g>
        ))}
        {shape()}
        {used && avg.value !== null && <line x1={left} x2={end} y1={y(avg.value)} y2={y(avg.value)} className="u5-avg-line" strokeDasharray="4 3" />}
        {used && (
          <>
            <text x={end + 6} y={avgY - 1} className="u5-avg-lbl">
              {avgTitle && <title>{avgTitle}</title>}
              {avgText}
            </text>
            <text x={end + 6} y={avgY + 12}>{t('usage.v5.avg')}</text>
          </>
        )}
        {peakText && (
          <>
            {!bars && <circle cx={x(peakI)} cy={y(high)} r={3.5} className="u5-dot" />}
            <text x={Math.max(left + peakHalf, Math.min(end - peakHalf, x(peakI)))} y={Math.max(12, y(high) - 9)} textAnchor="middle" className="u5-peak-lbl">{peakText}</text>
          </>
        )}
        {ticks.map((k) => <text key={k.at} x={k.at} y={H - 7} textAnchor="middle" className="u5-tick-lbl">{k.text}</text>)}
        {cur !== null && point && (
          <g>
            <line x1={x(cur)} x2={x(cur)} y1={TOP} y2={base} className="u5-hover-line" />
            {!bars && <circle cx={x(cur)} cy={y(own[cur]!)} r={3.5} className="u5-dot" />}
          </g>
        )}
      </svg>
      <div role="status">
        {cur !== null && point && (
          <div className="u5-chart-tip" style={{ left: `clamp(0px, ${x(cur) + TIP_W + 12 > width ? x(cur) - TIP_W - 12 : x(cur) + 12}px, calc(100% - ${TIP_W}px))` }}>
            <div className="u5-tip-total">
              <span>{point.wd ? `${point.wd}, ${point.d}` : point.d}</span>
              <span>{show(point, null)}</span>
            </div>
            {PROVIDERS.map((p) => (
              <div key={p.id} className={`u5-tip-row${spot === p.id ? ' spot' : ''}`} data-p={p.id}>
                <i className="u5-swatch" />
                <span>{p.name}</span>
                <span>{show(point, p.id)}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

// The one sign of a pull request (and of a branch): its shape and its colour for each state. Shape and word say the state
// too, never the colour alone. Drawn for Nunchiro.
import type { Checks, PrKind } from '../board/prFacts';

export type PrShape = 'pr' | 'draft' | 'closed' | 'merged';
/** Two circles on the left, the third at this height on the right, and the lines. */
const DRAWN: Record<PrShape | 'branch', [y: number, path: string]> = {
  branch: [5, 'M4.5 5.6v4.8M11.5 6.6c0 2.6-4 2.2-6.4 4'],
  pr: [12, 'M4.5 5.6v4.8M11.5 10.4V6.5a2 2 0 0 0-2-2H8M9.5 3 8 4.5 9.5 6'],
  draft: [12, 'M4.5 5.6v4.8M11.5 3.4v.6M11.5 7v.6'],
  merged: [8.5, 'M4.5 5.6v4.8M4.7 5.6c.6 2 2.4 2.9 5.2 2.9'],
  closed: [12, 'M4.5 5.6v4.8M11.5 10.4V8M10 2.8l3 3M13 2.8l-3 3'],
};
/** No orange: that colour means "your turn". */
const CHECKS_TONE: Record<Checks, string> = { pass: 'var(--light-done)', fail: 'var(--light-bad)', pending: 'var(--light-run)', none: 'var(--muted)' };

/** `checks` null: the app does not know them, which is grey like a pull request without any. */
export const prLook = (kind: PrKind, checks: Checks | null): { shape: PrShape; tone: string } =>
  kind === 'open' ? { shape: 'pr', tone: CHECKS_TONE[checks ?? 'none'] } : { shape: kind, tone: kind === 'merged' ? 'var(--tool-mcp)' : 'var(--muted)' };

export function PrMark({ shape, tone }: { shape: PrShape | 'branch'; tone?: string }) {
  const [y, path] = DRAWN[shape];
  return (
    <svg className="oi si" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" style={{ color: tone }} data-shape={shape} aria-hidden="true">
      <circle cx="4.5" cy="4" r="1.6" />
      <circle cx="4.5" cy="12" r="1.6" />
      <circle cx="11.5" cy={y} r="1.6" />
      <path d={path} />
    </svg>
  );
}

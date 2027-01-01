// Home lead digest read and chip count (extracted from HomeParts.tsx when TeamView was retired into the Board).
import { useEffect, useState } from 'react';
import { hasRefusalCode, type CoreClient } from '../api';
import type { T } from '../i18n';
import { useScheduleList } from '../schedule/schedules';
import { status, type Decision, type Session } from '../types';

/** crates/nunchiro-core/src/ledger.rs `DigestRow`. */
export type DigestRow = { project: string; lead?: string; lead_state?: string; open: number; needs: number; oldest?: string; working: number; at: number; line: string; merged: number; decisions: number };
/** a schedule whose last run failed or could not start. */
export type FailedRun = { schedule: string; line: string; reason: string; at: number; session?: string };
export type Digest = { projects: DigestRow[]; failed: FailedRun[] };

const POLL_MS = 15_000;
export function useDigest(core: CoreClient, on: boolean, sessions: Session[], owner: Decision[], since = 0): Digest | null {
  const [rows, setRows] = useState<Digest | null>(null);
  const [read, setRead] = useState(0);
  useEffect(() => {
    setRows(null);
    if (!on) return;
    let later: ReturnType<typeof setTimeout> | undefined;
    const tick = () => {
      if (document.visibilityState !== 'visible') return;
      setRead((n) => n + 1);
      clearTimeout(later);
      later = setTimeout(() => setRead((n) => n + 1), 1000);
    };
    const timer = setInterval(tick, POLL_MS);
    const off = core.onRoom(tick);
    const offOpen = core.onSchedules(() => setRead((n) => n + 1));
    document.addEventListener('visibilitychange', tick);
    window.addEventListener('focus', tick);
    return () => (clearInterval(timer), clearTimeout(later), off(), offOpen(), document.removeEventListener('visibilitychange', tick), window.removeEventListener('focus', tick));
  }, [core, on]);
  const runs = (useScheduleList() ?? []).map((s) => (s.last?.result === 'failed' ? s.id : '')).join(',');
  const facts = sessions.map((s) => `${s.id}:${s.state}:${status(s)}:${s.pending.length}`).join(',') + owner.map((d) => d.id).join(',') + runs;
  useEffect(() => {
    if (!on) return;
    let live = true;
    let again: ReturnType<typeof setTimeout> | undefined;
    core.request({ op: 'task', operation: 'digest', text: String(since) }).then(
      (r) => live && setRows(((d) => ({ projects: d.projects ?? [], failed: d.failed_runs ?? [] }))(r as { projects?: DigestRow[]; failed_runs?: FailedRun[] })),
      (e: unknown) => void (live && hasRefusalCode(e, 'too_many_requests') && (again = setTimeout(() => live && setRead((n) => n + 1), 1000))),
    );
    return () => void ((live = false), clearTimeout(again));
  }, [core, on, facts, read, since]);
  return rows;
}

/** The Home lead's chip: "3 projects · 2 needs you". */
export function homeCount(t: T, { projects: rows }: Digest, waiting: number) {
  const n = t(rows.length === 1 ? 'home.chip.one' : 'home.chip.other', { n: rows.length });
  return waiting ? `${n} · ${t('lead.tasks.needs', { n: waiting })}` : n;
}

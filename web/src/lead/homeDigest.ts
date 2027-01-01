// Home lead digest read and chip count (extracted from HomeParts.tsx when TeamView was retired into the Board).
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { hasRefusalCode, type CoreClient } from '../api';
import type { T } from '../i18n';
import { useScheduleList } from '../schedule/schedules';
import { status, type Decision, type Session } from '../types';
import { useCoreOpened } from './lead';

/** crates/nunchiro-core/src/ledger.rs `DigestRow`. */
export type DigestRow = { project: string; lead?: string; lead_state?: string; open: number; needs: number; oldest?: string; working: number; at: number; line: string; merged: number; decisions: number };
/** a schedule whose last run failed or could not start. */
export type FailedRun = { schedule: string; line: string; reason: string; at: number; session?: string };
export type Digest = { projects: DigestRow[]; failed: FailedRun[] };

const POLL_MS = 15_000;
const ANSWER_MS = 10_000;

// The rail owns one reader. Board and Home subscribe only while they need project rows.
let rows: Digest | null = null;
const listeners = new Set<() => void>();
const demand = new Set<() => void>();
const publish = (next: Digest | null) => {
  rows = next;
  listeners.forEach((notify) => notify());
};
const subscribe = (notify: () => void) => {
  listeners.add(notify);
  demand.forEach((f) => f());
  return () => {
    listeners.delete(notify);
    demand.forEach((f) => f());
  };
};
const subscribeDemand = (notify: () => void) => {
  demand.add(notify);
  return () => void demand.delete(notify);
};
const idle = () => () => {};

export function useDigest(on: boolean) {
  return useSyncExternalStore(on ? subscribe : idle, () => on ? rows : null);
}

export function useDigestReader(core: CoreClient, sessions: Session[], owner: Decision[]) {
  const list = useScheduleList();
  const projects = useSyncExternalStore(subscribeDemand, () => listeners.size > 0);
  const failed = !!list?.some((s) => s.last?.result === 'failed');
  const active = projects || failed;
  const facts = sessions.map((s) => `${s.id}:${s.state}:${status(s)}:${s.pending.length}`).join(',') + owner.map((d) => d.id).join(',');
  const latest = useRef(list);
  latest.current = list;
  const [answer, setAnswer] = useState<{ list: typeof list; digest: Digest } | null>(null);
  const opened = useCoreOpened(core);
  const period = useRef<{ asking: boolean; again: boolean; later?: ReturnType<typeof setTimeout>; busy?: boolean } | null>(null);
  const delay = useCallback((read: () => void) => {
    const q = period.current;
    if (!q) return;
    clearTimeout(q.later);
    q.later = setTimeout(() => {
      if (period.current !== q) return;
      q.busy = false;
      read();
    }, 1000);
  }, []);
  const read = useCallback(() => {
    const q = period.current;
    if (!q || q.busy || document.hidden) return;
    if (q.asking) {
      q.again = true;
      return;
    }
    q.asking = true;
    const about = latest.current;
    const end = (digest?: Digest) => {
      if (finished || period.current !== q) return;
      finished = true;
      clearTimeout(timer);
      q.asking = false;
      if (digest && about === latest.current) {
        publish(digest);
        setAnswer({ list: about, digest });
      }
      if (q.again) {
        q.again = false;
        read();
      }
    };
    let finished = false;
    const timer = setTimeout(() => end(), ANSWER_MS);
    core.request({ op: 'task', operation: 'digest', text: '0' }).then(
      (r) => {
        const d = r as { projects?: DigestRow[]; failed_runs?: FailedRun[] };
        end({ projects: d.projects ?? [], failed: d.failed_runs ?? [] });
      },
      (error: unknown) => {
        if (!finished && period.current === q && hasRefusalCode(error, 'too_many_requests')) {
          q.busy = true;
          q.again = false;
          delay(read);
        }
        end();
      },
    );
  }, [core, delay]);
  useEffect(() => {
    publish(null);
    setAnswer(null);
    if (!active) return;
    period.current = { asking: false, again: false };
    const timer = setInterval(read, POLL_MS);
    const off = core.onRoom(() => {
      read();
      delay(read);
    });
    document.addEventListener('visibilitychange', read);
    window.addEventListener('focus', read);
    return () => {
      clearInterval(timer);
      clearTimeout(period.current?.later);
      period.current = null;
      off();
      document.removeEventListener('visibilitychange', read);
      window.removeEventListener('focus', read);
    };
  }, [active, core, read, delay, opened]);
  useEffect(() => {
    if (active) read();
  }, [active, read, list, projects ? facts : '', opened]);
  return answer;
}

/** The Home lead's chip: "3 projects · 2 needs you". */
export function homeCount(t: T, { projects: rows }: Digest, waiting: number) {
  const n = t(rows.length === 1 ? 'home.chip.one' : 'home.chip.other', { n: rows.length });
  return waiting ? `${n} · ${t('lead.tasks.needs', { n: waiting })}` : n;
}

// OD28-01h: Claude usage from Anthropic (core claude_quota.rs; ADR 0001 outbound path 4). Off by default. Turning it on
// fetches nothing: only the owner's Refresh press (the status bar's popover, or Settings > Usage) sends one
// `claude_usage_read` for one Claude account, and the core keeps only the numbers, which arrive in the next
// `account_usage` like a status line's (the per-model weekly lines are its `extra_limits`). A failed read hides that
// account's model lines and says why; nothing retries.
import { useCallback, useSyncExternalStore } from 'react';
import type { Account, CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { Row, Switch } from '../settings/shell/Row';
import { useSharedFlag } from '../settings/useFeatureSetting';

export const QUOTA_KEY = 'usage.claude_quota';
export type QuotaLine = { busy?: boolean; error?: string };

// One state for the popover and the Usage page: a refresh in one shows in the other. `done` counts successful reads.
let state: { lines: Record<string, QuotaLine>; done: number } = { lines: {}, done: 0 };
const listeners = new Set<() => void>();
const subscribe = (l: () => void) => (listeners.add(l), () => void listeners.delete(l));
const put = (patch: Partial<typeof state>) => ((state = { ...state, ...patch }), listeners.forEach((l) => l()));
const setLine = (id: string, l: QuotaLine) => put({ lines: { ...state.lines, [id]: l } });

/** The Claude account the status bar shows: the one new sessions start on. */
export const barAccount = (list: Account[]) => {
  const claude = list.filter((a) => a.agent === 'claude');
  return claude.find((a) => a.session_default) ?? claude.find((a) => a.default) ?? claude[0];
};

export function useClaudeQuota(core: CoreClient) {
  const s = useSyncExternalStore(subscribe, () => state);
  const [on, setOn, error] = useSharedFlag(core, QUOTA_KEY);
  /** The owner's press: one read for account `id`, never while one runs. */
  const refresh = useCallback(
    async (id: string) => {
      if (!on || state.lines[id]?.busy) return;
      setLine(id, { busy: true });
      try {
        await core.request({ op: 'claude_usage_read', account: id });
        setLine(id, {});
        put({ done: state.done + 1 });
      } catch (e) {
        setLine(id, { error: rawError(e) });
      }
    },
    [core, on],
  );
  /** Why account `id`'s last read failed, while the feature is on. */
  const failed = (id: string) => (on ? s.lines[id]?.error : undefined);
  return { on, setOn, error, failed, refresh, done: s.done, busy: Object.values(s.lines).some((l) => l.busy) };
}

/** Settings > Usage: the switch and its one sentence. */
export function ClaudeQuotaSettings({ t, quota }: { t: T; quota: ReturnType<typeof useClaudeQuota> }) {
  return (
    <div className="cq" data-claude-quota>
      <Row
        label={t('claudeQuota.label')}
        desc={<span id="cq-desc">{t('claudeQuota.desc')}</span>}
        setting={QUOTA_KEY}
        control={<Switch label={t('claudeQuota.label')} describedBy="cq-desc" setting={QUOTA_KEY} checked={quota.on} onChange={(v) => void quota.setOn(v)} />}
      />
      <ErrorLine t={t} error={quota.error} />
    </div>
  );
}

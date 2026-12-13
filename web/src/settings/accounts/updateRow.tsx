// Ticket 358, mock #update: a tool's update progress, 취소 and 다시 시도 (the 새 버전 mark is updates.tsx). Mounted beside a
// row's version cell; `tool` and `path` pick the row, so a row running some other binary than the table's shows nothing.
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import type { AcpRow, CoreClient, ToolUpdate } from '../../api';
import { Chip, Ln, type T } from './providers';
import { plainError, tipError } from '../../errors';
import { useScope } from '../shell/scope';

const ACTIVE_MS = 1_000;
const IDLE_MS = 5_000; // Providers page is open: the core answers from memory, so updates started elsewhere show quickly
const BACKGROUND_MS = 300_000; // StatusBar / closed Providers page: calm 5-minute background cadence when idle

export type UpdatePollMode = 'active' | 'background';

const formatBytes = (n: number) =>
  n < 1024 ? `${n} B` : n < 1024 * 1024 ? `${(n / 1024).toFixed(1)} KB` : `${(n / (1024 * 1024)).toFixed(1)} MB`;

// One poll shared by all subscribers, using fast cadence only while an update runs or the Providers page is open.
let rows: ToolUpdate[] = [];
let polling: CoreClient | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
let latest = 0;
let lastRunningOrUnchecked = true;
const listeners = new Set<() => void>();
const activeListeners = new Set<() => void>();

export async function poll(core: CoreClient) {
  clearTimeout(timer);
  const mine = ++latest;
  let active = true;
  try {
    const r = await core.agentUpdates();
    if (mine !== latest) return;
    rows = r.rows;
    active = !r.checked || rows.some((x) => x.run?.phase === 'running');
    listeners.forEach((l) => l());
  } catch {
    if (mine !== latest) return; // a lost core: the next tick tries again
  }
  lastRunningOrUnchecked = active;
  const delay = active ? ACTIVE_MS : activeListeners.size > 0 ? IDLE_MS : BACKGROUND_MS;
  timer = setTimeout(() => void poll(core), delay);
}

function subscribe(core: CoreClient, listener: () => void, mode: UpdatePollMode) {
  const hadActive = activeListeners.size > 0;
  listeners.add(listener);
  if (mode === 'active') activeListeners.add(listener);
  if (polling !== core) {
    polling = core;
    void poll(core);
  } else if (!hadActive && activeListeners.size > 0) {
    // Providers page opened while a calm background timer was sleeping: poll now and switch to active cadence.
    void poll(core);
  }
  return () => {
    listeners.delete(listener);
    activeListeners.delete(listener);
    if (!listeners.size) {
      polling = null;
      latest++;
      clearTimeout(timer);
      rows = [];
      lastRunningOrUnchecked = true;
      return;
    }
    if (mode === 'active' && activeListeners.size === 0 && !lastRunningOrUnchecked && polling === core) {
      // Providers page closed while idle: drop back to the calm background cadence immediately.
      clearTimeout(timer);
      timer = setTimeout(() => void poll(core), BACKGROUND_MS);
    }
  };
}

const EMPTY_UPDATES: ToolUpdate[] = [];
const noopSubscribe = () => () => {};

/** Subscribes to the local core's tool update rows without requiring Settings ScopeProvider. */
export function useLocalUpdates(core: CoreClient, enabled = true, mode: UpdatePollMode = 'background') {
  const listen = useCallback((l: () => void) => (enabled ? subscribe(core, l, mode) : noopSubscribe()), [core, enabled, mode]);
  return useSyncExternalStore(listen, () => (enabled ? rows : EMPTY_UPDATES));
}

export function useUpdates(core: CoreClient) {
  const { isRemote } = useScope();
  return useLocalUpdates(core, !isRemote, 'active');
}

/** Maps a core update tool id to its provider row id in Settings > Providers. */
export function updateProviderId(tool: ToolUpdate['tool']): string {
  return tool === 'antigravity_runtime' ? 'antigravity' : tool;
}

/** Count of distinct installed providers with a confirmed available update (excluding disabled tools and in-flight updates). */
export function availableUpdateCount(updates: readonly ToolUpdate[], agentsOff: readonly string[] = []): number {
  const providers = new Set<string>();
  for (const r of updates) {
    if (!r.newer || r.run?.phase === 'running') continue;
    const id = updateProviderId(r.tool);
    if (agentsOff.includes(id)) continue;
    providers.add(id);
  }
  return providers.size;
}

/** Whether a specific provider row in Settings > Providers has a confirmed available update. */
export function providerHasUpdate(updates: readonly ToolUpdate[], providerId: string, path?: string | null): boolean {
  return updates.some((r) => {
    if (!r.newer || r.run?.phase === 'running') return false;
    if (providerId === 'antigravity' && r.tool === 'antigravity_runtime') return true;
    return r.tool === providerId && (path == null || r.path === path);
  });
}

export function UpdateRow({ t, core, tool, path, onChanged }: { t: T; core: CoreClient; tool: string; path?: string | null; onChanged: () => Promise<unknown> }) {
  const row = useUpdates(core).find((r) => r.tool === tool && r.path === path);
  const run = row?.run;
  const running = run?.phase === 'running';
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');

  // An update that ended changed what the row's own version cell should read.
  const was = useRef(false);
  useEffect(() => {
    if (was.current && !running) void onChanged().catch(() => {});
    was.current = running;
  }, [running, onChanged]);

  if (!row) return null;
  const act = (op: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    op().then(
      () => void poll(core),
      (e) => setError(e),
    ).finally(() => setBusy(false));
  };
  const version = row.latest ?? '';
  const words = running
    ? run.text || (version ? t('providerUpdate.installing', { version }) : t('providerUpdate.installingAny'))
    : run?.phase === 'unchanged'
      ? t('providerUpdate.unchanged')
      : version
        ? t('providerUpdate.failed', { version })
        : t('providerUpdate.failedAny');
  const reason = run?.reason === 'timed_out' ? t('providerUpdate.timedOut') : run?.reason === 'start_failed' ? t('providerUpdate.startFailed') : '';
  const line = running ? words : [words, reason, run?.text].filter(Boolean).join(' · ');
  return (
    <>
      {run && (
        <>
          {/* Ticket 480: a failure reads plainly; its raw reason is the tooltip. */}
          <span className="upd-meta" title={error ? tipError(t, error) : running ? run.text || undefined : undefined}>
            <span className={running ? 'upd-line' : 'upd-line wrap'}>{error ? plainError(t, error) : line}</span>
            {running && (
              <span className="bar" role="progressbar" aria-label={t('providerUpdate.progress')}>
                <i className="ind" />
              </span>
            )}
          </span>
          <span className="upd-act">
            {running ? (
              <button type="button" className="btn" disabled={busy} onClick={() => act(() => core.agentUpdateCancel(row.tool))}>
                {t('providerUpdate.cancel')}
              </button>
            ) : (
              <button type="button" className="btn" disabled={busy} onClick={() => act(() => core.agentUpdateStart(row.tool))}>
                {t('providerUpdate.retry')}
              </button>
            )}
          </span>
          <span className="upd-st">{running ? <span className="pchip upd-run">{t('providerUpdate.updating')}</span> : run.phase === 'unchanged' ? <Chip word={t('providerUpdate.unchangedChip')} /> : <Chip word={t('providerUpdate.failedChip')} tone="bad" />}</span>
        </>
      )}
    </>
  );
}

/** Antigravity managed runtime installer row: pinned version & size, CLI-replacement warning, live progress, cancel, retry. */
export function AntigravityRuntimeRow({ t, core, acpRow, onChanged }: { t: T; core: CoreClient; acpRow: AcpRow; onChanged: () => Promise<unknown> }) {
  const row = useUpdates(core).find((r) => r.tool === 'antigravity_runtime');
  const run = row?.run;
  const running = run?.phase === 'running';
  const failed = run?.phase === 'failed';
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');

  // When the runtime install finishes, reload the ACP rows so the approval step appears immediately.
  const was = useRef(false);
  useEffect(() => {
    if (was.current && !running) void onChanged().catch(() => {});
    was.current = running;
  }, [running, onChanged]);

  if (!row || !row.can_update) return null;
  const act = (op: () => Promise<unknown>) => {
    setBusy(true);
    setError('');
    op().then(
      () => void poll(core),
      (e) => setError(e),
    ).finally(() => setBusy(false));
  };
  const version = row.latest ?? '';
  const size = row.size_bytes != null ? formatBytes(row.size_bytes) : '';
  const installedHere = !!row.installed && !!row.path && (acpRow.command === row.path || acpRow.found_path === row.path);
  const replacesCli =
    acpRow.state === 'approved' &&
    (!acpRow.command.includes('/providers/antigravity/runtime/') || (installedHere && row.newer));
  const done = run?.done_bytes ?? null;
  const total = run?.total_bytes ?? null;
  const pct = done != null && total != null && total > 0 ? Math.min(100, Math.round((done / total) * 100)) : null;
  const progressText = done != null && total != null && total > 0 ? t('providerUpdate.runtimeProgress', { done: formatBytes(done), total: formatBytes(total) }) : '';
  const runLine = [run?.text || t('providerUpdate.runtimeInstalling', { version }), progressText].filter(Boolean).join(' · ');
  const reason = run?.reason === 'timed_out' ? t('providerUpdate.timedOut') : run?.reason === 'start_failed' ? t('providerUpdate.startFailed') : '';
  const failLine = [t('providerUpdate.runtimeFailed'), reason, run?.text].filter(Boolean).join(' · ');

  return (
    <div data-field="antigravity-runtime">
      <Ln k={t('providerUpdate.runtimeLabel')} sp>
        {running ? (
          <>
            <span className="upd-meta" title={run.text || undefined}>
              <span className="upd-line">{runLine}</span>
              <span className="bar" role="progressbar" aria-label={t('providerUpdate.progress')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct ?? undefined}>
                {pct != null ? <i style={{ width: `${pct}%` }} /> : <i className="ind" />}
              </span>
            </span>
            <span className="prv-end">
              <button type="button" className="btn" disabled={busy} onClick={() => act(() => core.agentUpdateCancel('antigravity_runtime'))}>
                {t('providerUpdate.cancel')}
              </button>
            </span>
          </>
        ) : (
          <>
            <span data-field="antigravity-runtime-meta">
              {installedHere ? t('providerUpdate.runtimeInstalled', { version: row.installed ?? version }) : size ? t('providerUpdate.runtimeMeta', { version, size }) : version}
              {installedHere && row.newer && <span data-field="antigravity-runtime-newer"> · {t('providerUpdate.new', { version })}</span>}
            </span>
            <span className="prv-end">
              <button type="button" className={`btn${installedHere && !row.newer ? '' : ' p'}`} disabled={busy} onClick={() => act(() => core.agentUpdateStart('antigravity_runtime'))}>
                {t(failed ? 'providerUpdate.retry' : 'providerUpdate.runtimeInstall')}
              </button>
            </span>
          </>
        )}
      </Ln>
      {replacesCli && !running && (
        <p className="prv-note" data-field="antigravity-runtime-warning">
          {t('providerUpdate.runtimeReplaceCli')}
        </p>
      )}
      {!!error && (
        <p role="alert" className="prv-note bad" data-field="antigravity-runtime-error" title={tipError(t, error)}>
          {plainError(t, error)}
        </p>
      )}
      {failed && !error && (
        <p role="alert" className="prv-note bad" data-field="antigravity-runtime-error">
          {failLine}
        </p>
      )}
    </div>
  );
}

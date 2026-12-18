// Hands Control Pane: ordinary occupant of the side slot / widget registry (adds zero new layout hosts).
// Displays active leases with live countdown clocks, global kill-switch control (⌃⌥⌘.),
// on-demand per-verb target window PNG with highlighted element ring (or honest Handoff state),
// indexed AX outline, and chronological step log.
import { useCallback, useEffect, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { plain } from '../chat/pending';
import { ErrorLine } from '../errors';
import { registeredPage, useRegistry } from '../features/registry';
import type { T } from '../i18n';
import { openSetting } from '../settings/agents/open';
import type { HandsOp } from '../wire/hands.gen';
import { sendHands } from './send';
import { LiveView } from './LiveView';
import './hands-pane.css';

export interface HandsLeaseView {
  lease_id: string;
  session_id: string;
  bundle_id: string;
  team_id: string;
  generation: number;
  ops_left: number;
  /** Absent: it has no time limit, only a step limit and the chat's end. */
  expires_at_ms?: number;
}

export interface ElementRing {
  x: number;
  y: number;
  w: number;
  h: number;
  window_w: number;
  window_h: number;
}

export interface LatestWitness {
  png_sha256: string;
  bundle_id: string;
  window_title: string;
  width: number;
  height: number;
  ring?: ElementRing | null;
  ts_ms: number;
}

export interface AxOutlineNode {
  index: number;
  role: string;
  label: string;
}

export interface LatestAxOutline {
  bundle_id: string;
  window_title: string;
  ts_ms: number;
  nodes: AxOutlineNode[];
}

export type StepLogStatus = 'ok' | 'handoff' | 'refused' | 'may_have_run';

export interface StepLogEntry {
  id: number;
  ts_ms: number;
  session_id?: string | null;
  bundle_id: string;
  verb: string;
  status: StepLogStatus;
  summary: string;
  ring_png_id?: string | null;
  ring?: ElementRing | null;
}

export interface HandsPaneStateReply {
  type: 'hands_pane_state';
  available: boolean;
  kill_switch_ready: boolean;
  /** The owner stopped Hands, or one chat or app of it, and has not resumed it; absent from an older core. */
  stopped?: boolean;
  hotkey: string;
  /** Apps the owner works in by hand now, and apps hidden after a sign-in; absent from an older core. */
  takeovers?: { session_id: string; bundle_id: string; app_name?: string | null; since_ms: number }[];
  /** `*`: every app, when the list of sign-ins cannot be read. */
  sign_in_locks?: { bundle_id: string; app_name?: string | null }[];
  leases: HandsLeaseView[];
  ax_outline?: LatestAxOutline | null;
  latest_witness?: LatestWitness | null;
  log: StepLogEntry[];
}

/** Apps in the owner's hands, and apps that stay hidden after a sign-in. Only this window ends either. */
function SignIns({ core, state, refresh, onError, t }: { core: CoreClient; state: HandsPaneStateReply | null; refresh: () => Promise<void>; onError: (e: unknown) => void; t: T }) {
  const [busy, setBusy] = useState(false);
  const held = state?.takeovers ?? [];
  const locks = (state?.sign_in_locks ?? []).filter((l) => !held.some((h) => h.bundle_id === l.bundle_id));
  if (held.length + locks.length === 0) return null;
  const run = async (op: HandsOp, target: Record<string, unknown>) => {
    setBusy(true);
    onError(null);
    try {
      await sendHands(core, op, target);
      await refresh();
    } catch (e) {
      onError(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section className="hp-sec" aria-label={t('hands.pane.signin')}>
      <h3 className="hp-sec-title">{t('hands.pane.signin')}</h3>
      {held.map((h) => (
        <div className="hp-meta-row" key={`${h.session_id} ${h.bundle_id}`} data-takeover={h.bundle_id}>
          <span className="hp-pill" data-tone="warn">
            {t('hands.pane.inControl', { app: plain(h.app_name || h.bundle_id) })}
          </span>
          <button type="button" className="hp-pick" data-act="hand-back" disabled={busy} onClick={() => void run('hands_hand_back', { session_id: h.session_id, bundle_id: h.bundle_id })}>
            {t('hands.sign.done')}
          </button>
        </div>
      ))}
      {locks.map((l) => {
        const app = l.bundle_id === '*' ? null : plain(l.app_name || l.bundle_id);
        return (
          <div className="hp-meta-row" key={l.bundle_id} data-sign-in-lock={l.bundle_id}>
            <span className="hp-pill" data-tone="warn">
              {app === null ? t('hands.pane.lockedAll') : t('hands.pane.locked', { app })}
            </span>
            <button type="button" className="hp-pick" data-act="clear-sign-in-lock" title={app === null ? t('hands.pane.clearAllTip') : t('hands.pane.clearLockTip', { app })} disabled={busy} onClick={() => void run('hands_clear_sign_in_lock', { bundle_id: l.bundle_id })}>
              {t('hands.pane.clearLock')}
            </button>
          </div>
        );
      })}
    </section>
  );
}

const POLL_MS = 2000;
const HEX_SHA256 = /^[0-9a-f]{64}$/i;
const VALID_B64 = /^[A-Za-z0-9+/=\s]+$/;

function clampRing(ring: ElementRing | null | undefined): ElementRing | null {
  if (!ring) return null;
  const { x, y, w, h, window_w, window_h } = ring;
  if (
    !Number.isFinite(x) ||
    !Number.isFinite(y) ||
    !Number.isFinite(w) ||
    !Number.isFinite(h) ||
    !Number.isFinite(window_w) ||
    !Number.isFinite(window_h)
  ) {
    return null;
  }
  if (window_w <= 0 || window_h <= 0 || x < 0 || y < 0 || w <= 0 || h <= 0) return null;
  if (x >= window_w || y >= window_h) return null;
  const clampedW = Math.min(w, window_w - x);
  const clampedH = Math.min(h, window_h - y);
  if (clampedW <= 0 || clampedH <= 0) return null;
  return { x, y, w: clampedW, h: clampedH, window_w, window_h };
}

function formatCountdown(expiresAtMs: number, nowMs: number): string {
  const leftSec = Math.max(0, Math.floor((expiresAtMs - nowMs) / 1000));
  const mins = Math.floor(leftSec / 60);
  const secs = leftSec % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

function formatTime(tsMs: number): string {
  const d = new Date(tsMs);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}:${String(d.getSeconds()).padStart(2, '0')}`;
}

function statusTone(status: StepLogStatus): 'ok' | 'warn' | 'bad' {
  if (status === 'ok') return 'ok';
  if (status === 'handoff') return 'warn';
  return 'bad';
}

function WitnessView({
  core,
  witness,
  lastHandoffUnavailable,
  t,
}: {
  core: CoreClient;
  witness: LatestWitness | null | undefined;
  lastHandoffUnavailable: boolean;
  t: T;
}) {
  const [shot, setShot] = useState<{ sha: string; url: string } | null>(null);
  const [failedSha, setFailedSha] = useState<string | null>(null);
  const rawSha = !lastHandoffUnavailable ? (witness?.png_sha256 ?? '') : '';
  const sha = HEX_SHA256.test(rawSha) ? rawSha.toLowerCase() : '';

  useEffect(() => {
    if (!sha) {
      setShot(null);
      setFailedSha(null);
      return;
    }
    let live = true;
    setFailedSha(null);
    sendHands(core, 'hands_witness_shot', { sha })
      .then((res) => {
        if (!live) return;
        const r = res as { png_b64?: unknown };
        const b64 = typeof r?.png_b64 === 'string' ? r.png_b64.trim() : '';
        if (b64 && VALID_B64.test(b64)) {
          setShot({ sha, url: `data:image/png;base64,${b64}` });
        } else {
          setShot(null);
          setFailedSha(sha);
        }
      })
      .catch(() => {
        if (live) {
          setShot(null);
          setFailedSha(sha);
        }
      });
    return () => {
      live = false;
    };
  }, [core, sha]);

  const activeUrl = shot && shot.sha === sha ? shot.url : null;
  const failed = Boolean(sha && failedSha === sha) || Boolean(witness && !lastHandoffUnavailable && !sha);

  if (lastHandoffUnavailable || !witness || failed || !activeUrl) {
    return (
      <p className="hp-empty" data-witness-empty data-tone={lastHandoffUnavailable || failed ? 'warn' : undefined}>
        {lastHandoffUnavailable || failed ? t('hands.pane.witnessHandoff') : t('hands.pane.witnessEmpty')}
      </p>
    );
  }

  const ring = clampRing(witness.ring);
  const ringStyle = ring
    ? {
        left: `${(ring.x / ring.window_w) * 100}%`,
        top: `${(ring.y / ring.window_h) * 100}%`,
        width: `${(ring.w / ring.window_w) * 100}%`,
        height: `${(ring.h / ring.window_h) * 100}%`,
      }
    : undefined;
  const target = witness.window_title ? `${witness.bundle_id} · ${witness.window_title}` : witness.bundle_id;

  return (
    <div className="hp-stage" data-witness-stage>
      <img className="hp-shot" src={activeUrl} alt={t('hands.pane.witnessAlt')} />
      {ringStyle && <div className="hp-ring" data-element-ring style={ringStyle} aria-hidden="true" />}
      <div className="hp-caption">
        <span className="hp-caption-mono" title={target}>
          {target}
        </span>
        <span className="hp-caption-mono">{witness.png_sha256.slice(0, 12)}</span>
      </div>
    </div>
  );
}

export function HandsPane({ core, t }: { core: CoreClient; t: T }) {
  useRegistry();
  const [state, setState] = useState<HandsPaneStateReply | null>(null);
  const [tab, setTab] = useState<'log' | 'outline'>('log');
  const [stopping, setStopping] = useState(false);
  const [resuming, setResuming] = useState(false);
  const [pickingBundle, setPickingBundle] = useState<string | null>(null);
  const [pickedBundles, setPickedBundles] = useState<Record<string, boolean>>({});
  const [liveBundle, setLiveBundle] = useState<string | null>(null);
  const [liveBusyBundle, setLiveBusyBundle] = useState<string | null>(null);
  const [error, setError] = useState<unknown>(null);
  const [nowMs, setNowMs] = useState(Date.now);
  const reqSeq = useRef(0);
  const liveOpSeqRef = useRef(0);
  const mounted = useRef(true);
  const liveBundleRef = useRef<string | null>(null);

  useEffect(() => {
    liveBundleRef.current = liveBundle;
  }, [liveBundle]);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      liveOpSeqRef.current += 1;
      const active = liveBundleRef.current;
      if (active) {
        liveBundleRef.current = null;
        void sendHands(core, 'hands_live_stream_stop', { bundle_id: active }).catch(() => {});
      }
    };
  }, [core]);

  const refresh = useCallback(async () => {
    const seq = ++reqSeq.current;
    try {
      const reply = (await sendHands(core, 'hands_pane_state')) as HandsPaneStateReply;
      if (!mounted.current || seq !== reqSeq.current) return;
      if (reply && reply.type === 'hands_pane_state') {
        setState(reply);
        setError(null);
      }
    } catch (e) {
      if (!mounted.current || seq !== reqSeq.current) return;
      setError(e);
    }
  }, [core]);

  useEffect(() => {
    void refresh();
    const poll = setInterval(() => void refresh(), POLL_MS);
    const unsub = core.onAnySnapshot(() => void refresh());
    return () => {
      clearInterval(poll);
      unsub();
    };
  }, [core, refresh]);

  const leases = state?.leases ?? [];
  const hasLeases = leases.length > 0;
  useEffect(() => {
    if (!hasLeases) return;
    setNowMs(Date.now());
    const tick = setInterval(() => setNowMs(Date.now()), 1000);
    return () => clearInterval(tick);
  }, [hasLeases]);

  // Auto-stop Live View if its lease disappears, kill-switch disarms, or helper goes offline.
  useEffect(() => {
    if (!liveBundle || !state) return;
    const stillLeased = state.leases.some((l) => l.bundle_id === liveBundle);
    if (!stillLeased || !state.available || !state.kill_switch_ready) {
      liveOpSeqRef.current += 1;
      const target = liveBundle;
      liveBundleRef.current = null;
      setLiveBundle(null);
      void sendHands(core, 'hands_live_stream_stop', { bundle_id: target }).catch(() => {});
    }
  }, [core, liveBundle, state]);

  // Prune pickedBundles for bundles no longer in state.leases and cancel stale in-flight starts.
  useEffect(() => {
    if (!state) return;
    const activeSet = new Set(state.leases.map((l) => l.bundle_id));
    setPickedBundles((prev) => {
      const keys = Object.keys(prev);
      if (keys.every((k) => activeSet.has(k))) return prev;
      const next: Record<string, boolean> = {};
      for (const k of keys) {
        if (activeSet.has(k)) next[k] = true;
      }
      return next;
    });
    if (
      liveBusyBundle &&
      (!activeSet.has(liveBusyBundle) || !state.available || !state.kill_switch_ready)
    ) {
      liveOpSeqRef.current += 1;
      setLiveBusyBundle(null);
    }
  }, [state, liveBusyBundle]);

  const handleStreamEnded = useCallback(() => {
    liveBundleRef.current = null;
    if (mounted.current) {
      setLiveBundle(null);
    }
  }, []);

  const onKillSwitch = async () => {
    liveOpSeqRef.current += 1;
    setStopping(true);
    setError(null);
    liveBundleRef.current = null;
    setLiveBundle(null);
    setLiveBusyBundle(null);
    setPickedBundles({});
    try {
      await sendHands(core, 'hands_kill_switch', { reason: 'pane_stop' });
      await refresh();
    } catch (e) {
      setError(e);
    } finally {
      setStopping(false);
    }
  };

  const onResume = async () => {
    setResuming(true);
    setError(null);
    try {
      await sendHands(core, 'hands_resume');
      await refresh();
    } catch (e) {
      setError(e);
    } finally {
      setResuming(false);
    }
  };

  const onWitnessPick = async (bundleId: string) => {
    setPickingBundle(bundleId);
    setError(null);
    try {
      await sendHands(core, 'hands_witness_pick', { bundle_id: bundleId });
      if (mounted.current) {
        setPickedBundles((prev) => ({ ...prev, [bundleId]: true }));
      }
      await refresh();
    } catch (e) {
      await refresh();
      if (mounted.current) {
        setError(e);
      }
    } finally {
      if (mounted.current) {
        setPickingBundle(null);
      }
    }
  };

  const onLiveToggle = async (bundleId: string) => {
    const seq = ++liveOpSeqRef.current;
    setLiveBusyBundle(bundleId);
    setError(null);
    try {
      if (liveBundle === bundleId) {
        liveBundleRef.current = null;
        setLiveBundle(null);
        await sendHands(core, 'hands_live_stream_stop', { bundle_id: bundleId });
      } else {
        if (liveBundle) {
          await sendHands(core, 'hands_live_stream_stop', { bundle_id: liveBundle }).catch(() => {});
        }
        if (!mounted.current || liveOpSeqRef.current !== seq) {
          return;
        }
        await sendHands(core, 'hands_live_stream_start', { bundle_id: bundleId });
        if (!mounted.current || liveOpSeqRef.current !== seq) {
          void sendHands(core, 'hands_live_stream_stop', { bundle_id: bundleId }).catch(() => {});
          return;
        }
        liveBundleRef.current = bundleId;
        setLiveBundle(bundleId);
      }
    } catch (e) {
      if (mounted.current && liveOpSeqRef.current === seq) {
        liveBundleRef.current = null;
        setLiveBundle(null);
        setError(e);
      }
    } finally {
      if (mounted.current && liveOpSeqRef.current === seq) {
        setLiveBusyBundle(null);
      }
    }
  };

  const hotkey = state?.hotkey || '⌃⌥⌘.';
  const logEntries = [...(state?.log ?? [])].reverse();
  const outlineNodes = state?.ax_outline?.nodes ?? [];
  const latestWitness = state?.latest_witness;
  const lastHandoffUnavailable = logEntries.some(
    (entry) =>
      entry.status === 'handoff' &&
      entry.summary.includes('pixel_witness_unavailable') &&
      (!latestWitness || entry.ts_ms >= latestWitness.ts_ms),
  );

  return (
    <div className="hpane" data-hands-pane role="region" aria-label={t('shell.widget.hands')}>
      <header className="hp-head">
        <div className="hp-bar">
          <div className="hp-title-row">
            <i className="hp-dot" data-online={state?.available ? 'true' : 'false'} aria-hidden="true" />
            <h2 className="hp-title">{t('hands.pane.title')}</h2>
          </div>
          <button
            type="button"
            className="hp-stop"
            data-act="kill-switch"
            disabled={stopping}
            onClick={() => void onKillSwitch()}
          >
            <span>{stopping ? t('hands.pane.stopping') : t('hands.pane.stopAll')}</span>
            <kbd className="hp-kbd">{hotkey}</kbd>
          </button>
        </div>
        <div className="hp-meta-row">
          <span className="hp-pill" data-tone={state?.available ? 'ok' : undefined}>
            {state?.available ? t('hands.pane.helperOnline') : t('hands.pane.helperOffline')}
          </span>
          <span className="hp-pill" data-kill-switch-ready={state?.kill_switch_ready ? 'true' : 'false'} data-tone={state?.kill_switch_ready ? 'ok' : 'warn'}>
            {state?.kill_switch_ready ? t('hands.pane.killSwitchReady') : t('hands.pane.killSwitchOff')}
          </span>
          <kbd className="hp-kbd">{hotkey}</kbd>
          {(!state?.available || !state?.kill_switch_ready) && registeredPage('permissions') && (
            <button
              type="button"
              className="hp-pick"
              data-act="open-permissions"
              onClick={() => openSetting('permissions', 'perm.accessibility', '[data-row="perm.accessibility"] button')}
            >
              {t('hands.pane.permissions')}
            </button>
          )}
        </div>
        {state?.stopped && (
          <div className="hp-meta-row" data-hands-stopped>
            <span className="hp-pill" data-tone="warn">
              {t('hands.pane.stopped')}
            </span>
            <button
              type="button"
              className="hp-pick"
              data-act="hands-resume"
              disabled={resuming}
              onClick={() => void onResume()}
            >
              {t('hands.pane.resume')}
            </button>
          </div>
        )}
        <ErrorLine t={t} error={error} className="hp-err" />
      </header>

      <SignIns core={core} state={state} refresh={refresh} onError={setError} t={t} />

      <section className="hp-sec" aria-label={t('hands.pane.leasesHeading')}>
        <h3 className="hp-sec-title">{t('hands.pane.leasesHeading')}</h3>
        {leases.length === 0 ? (
          <p className="hp-empty" data-leases-empty>
            {t('hands.pane.noLeases')}
          </p>
        ) : (
          <div className="hp-leases" data-leases-list>
            {leases.map((lease) => {
              const isLive = liveBundle === lease.bundle_id;
              const isBusy = liveBusyBundle === lease.bundle_id;
              const hasPicked = Boolean(
                pickedBundles[lease.bundle_id] ||
                  latestWitness?.bundle_id === lease.bundle_id ||
                  isLive,
              );
              return (
                <div className="hp-lease" key={lease.lease_id} data-lease-id={lease.lease_id}>
                  <span className="hp-lease-app" title={lease.bundle_id}>
                    {lease.bundle_id}
                  </span>
                  <span className="hp-lease-stats">
                    <span className="hp-clock" data-lease-clock>
                      {lease.expires_at_ms === undefined ? t('hands.pane.noTimeLimit') : formatCountdown(lease.expires_at_ms, nowMs)}
                    </span>
                    <span data-lease-ops>{t('hands.pane.opsLeft', { n: lease.ops_left })}</span>
                    <button
                      type="button"
                      className="hp-pick"
                      data-act="witness-pick"
                      data-bundle-id={lease.bundle_id}
                      disabled={pickingBundle !== null || !state?.available}
                      onClick={() => void onWitnessPick(lease.bundle_id)}
                    >
                      {pickingBundle === lease.bundle_id ? t('hands.pane.pickingWindow') : t('hands.pane.pickWindow')}
                    </button>
                    <button
                      type="button"
                      className="hp-live-btn"
                      data-act="live-toggle"
                      data-bundle-id={lease.bundle_id}
                      data-live-state={isLive ? 'live' : 'still'}
                      aria-pressed={isLive}
                      title={!hasPicked ? t('hands.pane.livePickFirst') : undefined}
                      disabled={liveBusyBundle !== null || !state?.available || (!isLive && !hasPicked)}
                      onClick={() => void onLiveToggle(lease.bundle_id)}
                    >
                      {isBusy
                        ? isLive
                          ? t('hands.pane.liveStopping')
                          : t('hands.pane.liveStarting')
                        : isLive
                          ? t('hands.pane.liveOn')
                          : t('hands.pane.liveOff')}
                    </button>
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </section>

      <section className="hp-sec" aria-label={t('hands.pane.witnessHeading')}>
        <h3 className="hp-sec-title">{t('hands.pane.witnessHeading')}</h3>
        {liveBundle ? (
          <LiveView key={liveBundle} core={core} bundleId={liveBundle} onStreamEnded={handleStreamEnded} t={t} />
        ) : (
          <WitnessView core={core} witness={state?.latest_witness} lastHandoffUnavailable={lastHandoffUnavailable} t={t} />
        )}
      </section>

      <section className="hp-sec" aria-label={t('hands.pane.tabLog')}>
        <div className="hp-tabs" role="tablist">
          <button
            type="button"
            role="tab"
            className="hp-tab"
            aria-selected={tab === 'log'}
            data-hp-tab="log"
            onClick={() => setTab('log')}
          >
            {t('hands.pane.tabLog')} ({logEntries.length})
          </button>
          <button
            type="button"
            role="tab"
            className="hp-tab"
            aria-selected={tab === 'outline'}
            data-hp-tab="outline"
            onClick={() => setTab('outline')}
          >
            {t('hands.pane.tabOutline')} ({outlineNodes.length})
          </button>
        </div>

        {tab === 'log' ? (
          logEntries.length === 0 ? (
            <p className="hp-empty" data-log-empty>
              {t('hands.pane.logEmpty')}
            </p>
          ) : (
            <ul className="hp-list" data-step-log>
              {logEntries.map((entry) => (
                <li className="hp-log-row" key={entry.id} data-log-status={entry.status}>
                  <div className="hp-log-top">
                    <span className="hp-log-verb">
                      {entry.verb}
                      {entry.bundle_id && entry.bundle_id !== '*' ? ` · ${entry.bundle_id}` : ''}
                    </span>
                    <span className="hp-pill" data-tone={statusTone(entry.status)} data-status-pill={entry.status}>
                      {t(`hands.pane.status.${entry.status}`)}
                    </span>
                  </div>
                  <p className="hp-log-summary">{entry.summary}</p>
                  <span className="hp-log-time">{formatTime(entry.ts_ms)}</span>
                </li>
              ))}
            </ul>
          )
        ) : outlineNodes.length === 0 ? (
          <p className="hp-empty" data-outline-empty>
            {t('hands.pane.outlineEmpty')}
          </p>
        ) : (
          <ul className="hp-list" data-ax-outline>
            {outlineNodes.map((node) => (
              <li className="hp-outline-row" key={node.index} data-ax-index={node.index}>
                <span className="hp-idx">[{node.index}]</span>
                <span className="hp-role">{node.role}</span>
                <span className="hp-label">{node.label}</span>
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

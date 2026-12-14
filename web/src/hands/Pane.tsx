// Hands Control Pane: ordinary occupant of the side slot / widget registry (adds zero new layout hosts).
// Displays active leases with live countdown clocks, global kill-switch control (⌃⌥⌘.),
// on-demand per-verb target window PNG with highlighted element ring (or honest Handoff state),
// indexed AX outline, and chronological step log.
import { useCallback, useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { rawError } from '../errors';
import type { T } from '../i18n';
import type { HandsOp } from '../wire/hands.gen';
import './hands-pane.css';

function sendHands(core: CoreClient, op: HandsOp, payload?: Record<string, unknown>) {
  return core.request(payload ? { op, ...payload } : { op });
}

export interface HandsLeaseView {
  lease_id: string;
  session_id: string;
  bundle_id: string;
  team_id: string;
  generation: number;
  ops_left: number;
  expires_at_ms: number;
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
  hotkey: string;
  leases: HandsLeaseView[];
  ax_outline?: LatestAxOutline | null;
  latest_witness?: LatestWitness | null;
  log: StepLogEntry[];
}

const POLL_MS = 2000;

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
  const [pngUrl, setPngUrl] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const sha = witness?.png_sha256 ?? '';

  useEffect(() => {
    if (!sha) {
      setPngUrl(null);
      setFailed(false);
      return;
    }
    let live = true;
    setFailed(false);
    sendHands(core, 'hands_witness_shot', { sha })
      .then((res) => {
        if (!live) return;
        const r = res as { png_b64?: string };
        if (r?.png_b64) setPngUrl(`data:image/png;base64,${r.png_b64}`);
        else setFailed(true);
      })
      .catch(() => {
        if (live) setFailed(true);
      });
    return () => {
      live = false;
    };
  }, [core, sha]);

  if (!witness || failed || !pngUrl) {
    return (
      <p className="hp-empty" data-witness-empty data-tone={lastHandoffUnavailable || failed ? 'warn' : undefined}>
        {lastHandoffUnavailable || failed ? t('hands.pane.witnessHandoff') : t('hands.pane.witnessEmpty')}
      </p>
    );
  }

  const ring = witness.ring;
  const hasRing = Boolean(ring && ring.window_w > 0 && ring.window_h > 0 && ring.w > 0 && ring.h > 0);
  const ringStyle = hasRing && ring
    ? {
        left: `${(ring.x / ring.window_w) * 100}%`,
        top: `${(ring.y / ring.window_h) * 100}%`,
        width: `${(ring.w / ring.window_w) * 100}%`,
        height: `${(ring.h / ring.window_h) * 100}%`,
      }
    : undefined;

  return (
    <div className="hp-stage" data-witness-stage>
      <img className="hp-shot" src={pngUrl} alt={t('hands.pane.witnessAlt')} />
      {ringStyle && <div className="hp-ring" data-element-ring style={ringStyle} aria-hidden="true" />}
      <div className="hp-caption">
        <span className="hp-caption-mono">
          {witness.bundle_id}
          {witness.window_title ? ` · ${witness.window_title}` : ''}
        </span>
        <span className="hp-caption-mono">{witness.png_sha256.slice(0, 12)}</span>
      </div>
    </div>
  );
}

export function HandsPane({ core, t }: { core: CoreClient; t: T }) {
  const [state, setState] = useState<HandsPaneStateReply | null>(null);
  const [tab, setTab] = useState<'log' | 'outline'>('log');
  const [stopping, setStopping] = useState(false);
  const [error, setError] = useState('');
  const [nowMs, setNowMs] = useState(Date.now);

  const refresh = useCallback(async () => {
    try {
      const reply = (await sendHands(core, 'hands_pane_state')) as HandsPaneStateReply;
      if (reply && reply.type === 'hands_pane_state') {
        setState(reply);
        setError('');
      }
    } catch (e) {
      setError(rawError(e));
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

  useEffect(() => {
    const tick = setInterval(() => setNowMs(Date.now()), 1000);
    return () => clearInterval(tick);
  }, []);

  const onKillSwitch = async () => {
    setStopping(true);
    setError('');
    try {
      await sendHands(core, 'hands_kill_switch', { reason: 'pane_stop' });
      await refresh();
    } catch (e) {
      setError(rawError(e));
    } finally {
      setStopping(false);
    }
  };

  const hotkey = state?.hotkey || '⌃⌥⌘.';
  const leases = state?.leases ?? [];
  const logEntries = [...(state?.log ?? [])].reverse();
  const outlineNodes = state?.ax_outline?.nodes ?? [];
  const lastHandoffUnavailable = logEntries[0]?.status === 'handoff' && logEntries[0]?.summary.includes('pixel_witness_unavailable');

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
        </div>
        {error && (
          <p className="hp-err" role="alert">
            {error}
          </p>
        )}
      </header>

      <section className="hp-sec" aria-label={t('hands.pane.leasesHeading')}>
        <h3 className="hp-sec-title">{t('hands.pane.leasesHeading')}</h3>
        {leases.length === 0 ? (
          <p className="hp-empty" data-leases-empty>
            {t('hands.pane.noLeases')}
          </p>
        ) : (
          <div className="hp-leases" data-leases-list>
            {leases.map((lease) => (
              <div className="hp-lease" key={lease.lease_id} data-lease-id={lease.lease_id}>
                <span className="hp-lease-app" title={lease.bundle_id}>
                  {lease.bundle_id}
                </span>
                <span className="hp-lease-stats">
                  <span className="hp-clock" data-lease-clock>
                    {formatCountdown(lease.expires_at_ms, nowMs)}
                  </span>
                  <span data-lease-ops>{t('hands.pane.opsLeft', { n: lease.ops_left })}</span>
                </span>
              </div>
            ))}
          </div>
        )}
      </section>

      <section className="hp-sec" aria-label={t('hands.pane.witnessHeading')}>
        <h3 className="hp-sec-title">{t('hands.pane.witnessHeading')}</h3>
        <WitnessView core={core} witness={state?.latest_witness} lastHandoffUnavailable={lastHandoffUnavailable} t={t} />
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

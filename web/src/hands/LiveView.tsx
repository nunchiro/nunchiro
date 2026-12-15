// Live single-window ScreenCaptureKit stream view and synthetic Bot Cursor SVG overlay.
// Ephemeral frames only (validated base64 JPEG/PNG + 64-hex SHA-256); zero disk persistence.
import type { CSSProperties } from 'react';
import { useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import type { HandsOp } from '../wire/hands.gen';

const LIVE_POLL_MS = 333;
const HEX_SHA256 = /^[0-9a-f]{64}$/i;
const VALID_B64 = /^[A-Za-z0-9+/=\s]+$/;
const VALID_CONTENT_TYPES = new Set(['image/jpeg', 'image/png']);
const ALLOWED_ACCENTS = new Set([
  '--light-run',
  '--nav-tone-purple',
  '--nav-tone-teal',
  '--nav-tone-indigo',
  '--nav-tone-green',
  '--nav-tone-pink',
]);

export interface BotCursorTelemetry {
  bundle_id: string;
  x: number;
  y: number;
  window_w: number;
  window_h: number;
  label: string;
  verb: string;
  accent_token: string;
  active: boolean;
  seq: number;
  ts_ms: number;
}

export interface HandsLiveFrameReply {
  type: 'hands_live_frame';
  active: boolean;
  bundle_id?: string | null;
  window_title?: string | null;
  content_type?: string | null;
  frame_b64?: string | null;
  sha256?: string | null;
  width: number;
  height: number;
  seq: number;
  ts_ms: number;
  fps: number;
  cursor?: BotCursorTelemetry | null;
}

function sendHands(core: CoreClient, op: HandsOp, payload?: Record<string, unknown>) {
  return core.request(payload ? { op, ...payload } : { op });
}

function normalizedCursor(cursor: BotCursorTelemetry | null | undefined) {
  if (!cursor || !cursor.active) return null;
  const { x, y, window_w, window_h } = cursor;
  if (
    !Number.isFinite(x) ||
    !Number.isFinite(y) ||
    !Number.isFinite(window_w) ||
    !Number.isFinite(window_h) ||
    window_w <= 0 ||
    window_h <= 0
  ) {
    return null;
  }
  const cx = Math.max(0, Math.min(x, window_w));
  const cy = Math.max(0, Math.min(y, window_h));
  const accent = ALLOWED_ACCENTS.has(cursor.accent_token) ? cursor.accent_token : '--light-run';
  return {
    leftPct: (cx / window_w) * 100,
    topPct: (cy / window_h) * 100,
    accent,
    label: cursor.label,
    verb: cursor.verb,
    seq: cursor.seq,
  };
}

function validatedFrameUrl(reply: HandsLiveFrameReply): { url: string; sha: string } | null {
  const ct = typeof reply.content_type === 'string' ? reply.content_type.trim() : '';
  const sha = typeof reply.sha256 === 'string' ? reply.sha256.trim().toLowerCase() : '';
  const b64 = typeof reply.frame_b64 === 'string' ? reply.frame_b64.trim() : '';
  if (!VALID_CONTENT_TYPES.has(ct) || !HEX_SHA256.test(sha) || !b64 || !VALID_B64.test(b64)) {
    return null;
  }
  return { url: `data:${ct};base64,${b64}`, sha };
}

export function LiveView({
  core,
  bundleId,
  onStreamEnded,
  t,
}: {
  core: CoreClient;
  bundleId: string;
  onStreamEnded: () => void;
  t: T;
}) {
  const [reply, setReply] = useState<HandsLiveFrameReply | null>(null);

  useEffect(() => {
    let alive = true;
    let inFlight = false;

    const pollOnce = async () => {
      if (!alive || inFlight) return;
      inFlight = true;
      try {
        const res = (await sendHands(core, 'hands_live_frame', {
          bundle_id: bundleId,
        })) as HandsLiveFrameReply;
        if (!alive) return;
        if (res && res.type === 'hands_live_frame') {
          if (!res.active) {
            onStreamEnded();
            return;
          }
          setReply(res);
        }
      } catch {
        // Keep last valid frame briefly on transient poll hiccup; core watchdog enforces teardown.
      } finally {
        inFlight = false;
      }
    };

    void pollOnce();
    const timer = setInterval(() => void pollOnce(), LIVE_POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [core, bundleId, onStreamEnded]);

  const frame = reply ? validatedFrameUrl(reply) : null;
  const cursor = normalizedCursor(reply?.cursor);
  const fpsVal = reply && Number.isFinite(reply.fps) ? reply.fps.toFixed(1) : '0.0';
  const flipX = Boolean(cursor && cursor.leftPct > 55);
  const windowTitle = reply?.window_title || '';
  const target = windowTitle ? `${bundleId} · ${windowTitle}` : bundleId;

  return (
    <div className="hp-stage hp-live-stage" data-live-stage data-live-bundle={bundleId}>
      <div className="hp-live-bar">
        <span className="hp-live-badge" data-live-badge>
          <i className="hp-live-dot" aria-hidden="true" />
          <span>{t('hands.pane.liveBadge')}</span>
        </span>
        <span className="hp-pill hp-live-fps" data-live-fps>
          {t('hands.pane.liveFps', { fps: fpsVal })}
        </span>
      </div>

      <div className="hp-live-canvas">
        {frame ? (
          <img
            className="hp-shot"
            data-live-stream="on"
            data-frame-sha={frame.sha}
            src={frame.url}
            alt={t('hands.pane.liveAlt')}
          />
        ) : (
          <p className="hp-empty hp-live-wait" data-live-waiting>
            {t('hands.pane.liveWaiting')}
          </p>
        )}

        {cursor && (
          <div className="hp-cursor-layer" aria-hidden="true">
            <div
              className="hp-cursor"
              data-bot-cursor
              data-cursor-seq={cursor.seq}
              data-cursor-accent={cursor.accent}
              data-flip-x={flipX ? '' : undefined}
              data-flip-y={cursor.topPct > 80 ? '' : undefined}
              style={
                {
                  left: `${cursor.leftPct}%`,
                  top: `${cursor.topPct}%`,
                  '--hp-cursor-accent': `var(${cursor.accent})`,
                  '--hp-cursor-room': flipX ? cursor.leftPct : 100 - cursor.leftPct,
                } as CSSProperties
              }
            >
              <span className="hp-cursor-pulse" key={cursor.seq} />
              <svg className="hp-cursor-svg" viewBox="0 0 18 22" width="18" height="22">
                <path
                  className="hp-cursor-arrow"
                  d="M2 2 L2 18 L6.8 13.8 L13.5 15.2 Z"
                  strokeWidth="1.6"
                  strokeLinejoin="round"
                />
              </svg>
              <span className="hp-cursor-tag" data-bot-cursor-tag>
                {cursor.verb}
                {cursor.label ? ` · ${cursor.label}` : ''}
              </span>
            </div>
          </div>
        )}
      </div>

      <div className="hp-caption">
        <span className="hp-caption-mono" title={target}>
          {target}
        </span>
        <span className="hp-caption-mono">{frame ? frame.sha.slice(0, 12) : '—'}</span>
      </div>
    </div>
  );
}

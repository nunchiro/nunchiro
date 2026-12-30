// ACP composer permission-mode chip: shows current canonical mode, live-switches advertised
// `availableModes` via `session/set_mode`, marks launch-only modes as `Applies after restart`
// (updating stored startup mode only), and respects `Allow Full access` off state.
import { useEffect, useId, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { plainError, rawError } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import type { CanonicalMode, Session } from '../types';
import { acpModeRows, CANONICAL_KEYS, chipDisabled } from './perm-chip';

export function AcpPermChip({ core, session, connected, t, typed = false }: { core: CoreClient; session: Session; connected: boolean; t: T; typed?: boolean }) {
  const labelOf = (m?: CanonicalMode) => (m ? t(CANONICAL_KEYS[m]) : t('chat.perm.mode'));
  const root = useRef<HTMLSpanElement>(null);
  const chip = useRef<HTMLButtonElement>(null);
  const reasonId = useId();
  const [open, setOpen] = useState(false);
  const [at, setAt] = useState(0);
  const [wait, setWait] = useState<CanonicalMode | null>(null);
  const [error, setError] = useState<unknown>('');

  const current = session.canonical_mode;
  const walk = session.mode_state?.walk;
  const rows = acpModeRows(session);
  const switching = !!wait || (!!walk && !walk.error);

  useEffect(() => {
    setOpen(false);
    setWait(null);
    setError('');
  }, [session.id]);

  useEffect(() => setError(''), [typed]);

  useEffect(() => {
    if (wait && (current === wait || walk?.error)) setWait(null);
  }, [current, walk?.error, wait]);

  useEffect(() => {
    if (!wait) return;
    const timer = setTimeout(() => setWait(null), 15000);
    return () => clearTimeout(timer);
  }, [wait]);

  useEffect(() => {
    if (open) root.current?.querySelector<HTMLElement>(`[role="menuitemradio"][data-i="${at}"]`)?.focus();
  }, [open, at]);

  const close = (back = true) => {
    setOpen(false);
    if (back) chip.current?.focus();
  };

  const pick = (i: number) => {
    const row = rows[i];
    if (!row || row.disabled) return;
    close();
    if (row.current && !row.live) return;
    setError('');
    if (row.live) setWait(row.canonical);
    core.setMode(session.id, row.canonical).catch((e) => {
      setWait(null);
      setError(e);
    });
  };

  const move = (to: number) => setAt((to + rows.length) % rows.length);
  const skipOn = current === 'full-access';
  const walkError = walk?.error;
  const reason = rows.find((r) => r.disabled)?.disabled;
  const restartMode = session.mode_state?.pending_restart_mode;
  const showRestart = restartMode && restartMode !== current;
  const label = labelOf(current);

  return (
    <span
      ref={root}
      className="perm-wrap"
      onBlur={(e) => e.relatedTarget && !e.currentTarget.contains(e.relatedTarget as Node) && close(false)}
      onKeyDown={(e) => {
        if (e.nativeEvent.isComposing || !open) return;
        if (e.key === 'Escape') return e.preventDefault(), e.stopPropagation(), close();
        if (e.key === 'ArrowDown') return e.preventDefault(), move(at + 1);
        if (e.key === 'ArrowUp') return e.preventDefault(), move(at - 1);
        if (e.key === 'Home') return e.preventDefault(), setAt(0);
        if (e.key === 'End') return e.preventDefault(), setAt(rows.length - 1);
        if (e.key === 'Tab') close(false);
      }}
    >
      <button
        ref={chip}
        type="button"
        className={`ch perm${skipOn ? ' skip' : ''}`}
        aria-label={`${t('chat.perm.label')} · ${label}`}
        aria-haspopup="menu"
        aria-expanded={open}
        title={skipOn ? t('mode.skipWarn') : t('mode.chipTitle', { mode: label })}
        data-mode={current ?? ''}
        aria-busy={switching || undefined}
        disabled={chipDisabled(session, connected, false)}
        onClick={() => switching || (open ? close(false) : (setAt(Math.max(0, rows.findIndex((r) => r.current))), setOpen(true)))}
      >
        <span className="pm-text">{switching && wait ? t('mode.walking', { mode: labelOf(wait) }) : label}</span> <span className="c" aria-hidden="true">▼</span>
      </button>
      {open && (
        <div className="perm-menu" role="menu" aria-label={t('mode.list')}>
          {rows.map((r, i) => (
            <button
              key={r.canonical}
              type="button"
              role="menuitemradio"
              aria-checked={r.current}
              aria-disabled={!!r.disabled || undefined}
              aria-describedby={r.disabled ? reasonId : undefined}
              className={`pi${r.canonical === 'full-access' ? ' skip' : ''}`}
              data-mode={r.canonical}
              data-live={r.live ? 'true' : 'false'}
              data-i={i}
              tabIndex={i === at ? 0 : -1}
              onMouseMove={() => setAt(i)}
              onClick={() => pick(i)}
            >
              <span className="ck">{r.current && <Icon name="check" size={14} />}</span>
              <span className="nm-col">
                <span className="nm">{labelOf(r.canonical)}</span>
                {r.canonical === 'full-access' && <span className="sub">{t('mode.fullSubtitle')}</span>}
                {r.appliesAfterRestart && !r.current && !r.pendingRestart && <span className="sub">{t('mode.appliesAfterRestart')}</span>}
              </span>
              {r.current ? <span className="d">{t('mode.current')}</span> : r.pendingRestart ? <span className="d">{t('mode.appliesAfterRestart')}</span> : null}
            </button>
          ))}
          {reason && (
            <p id={reasonId} className="perm-reason">
              {t(reason)}
            </p>
          )}
        </div>
      )}
      {error || walkError ? (
        <span className="perm-err" role="status" title={error ? rawError(error) : undefined}>
          {error ? plainError(t, error) : walkError}
        </span>
      ) : showRestart ? (
        <span className="perm-note" role="status">
          {t('mode.restartNotice', { mode: labelOf(restartMode) })}
        </span>
      ) : null}
    </span>
  );
}

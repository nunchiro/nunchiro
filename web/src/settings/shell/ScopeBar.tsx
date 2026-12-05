// Sticky 40px Scope bar for Settings pages that support per-project overrides (Providers, Team, Projects).
// PR 1 renders Project scope as a two-line listbox popover and "on this Mac" as plain text (no Host dropdown).
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import type { T } from '../../i18n';
import { Icon } from '../../icons/Icon';
import { basename } from '../../tree';
import { tilde } from './Row';
import { useScope } from './scope';

export function ScopeBar({ t }: { t: T }) {
  const { project, setProject, projects, announcement, overrideCount, resetAllOverrides } = useScope();
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const wrapRef = useRef<HTMLDivElement>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const listId = useId();

  const items = useMemo(
    () => [
      { value: '', label: t('shell.scope.all'), path: '' },
      ...projects.map((p) => ({ value: p, label: basename(p), path: tilde(p) })),
    ],
    [projects, t],
  );

  const selectedIndex = Math.max(
    0,
    items.findIndex((item) => item.value === project),
  );

  useEffect(() => {
    if (!open) return;
    setActive(selectedIndex);
  }, [open, selectedIndex]);

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (!wrapRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      setOpen(false);
      btnRef.current?.focus();
    };
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown, true);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true);
      document.removeEventListener('keydown', onKeyDown, true);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const el = listRef.current?.querySelectorAll<HTMLElement>('[role="option"]')[active];
    el?.focus();
  }, [open, active]);

  const choose = (value: string) => {
    setOpen(false);
    if (value !== project) setProject(value);
    btnRef.current?.focus();
  };

  const onListKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((i) => (i + 1) % items.length);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((i) => (i - 1 + items.length) % items.length);
    } else if (e.key === 'Home') {
      e.preventDefault();
      setActive(0);
    } else if (e.key === 'End') {
      e.preventDefault();
      setActive(items.length - 1);
    } else if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      const item = items[active];
      if (item) choose(item.value);
    } else if (e.key === 'Tab') {
      setOpen(false);
    }
  };

  const currentLabel = project ? basename(project) : t('shell.scope.all');

  return (
    <div className="sbar" role="group" aria-label={t('settings.scope.label')} data-scope={project || 'all'}>
      <div className="sbar-l">
        <span className="sbar-txt">{t('settings.scope.applying')}</span>
        <div className="sbar-wrap" ref={wrapRef}>
          <button
            ref={btnRef}
            type="button"
            className="sbar-pick"
            data-scope-trigger
            aria-haspopup="listbox"
            aria-expanded={open}
            aria-controls={open ? listId : undefined}
            aria-label={`${t('settings.scope.project')}: ${currentLabel}`}
            onClick={() => setOpen((v) => !v)}
          >
            <span className="sbar-val">{currentLabel}</span>
            <Icon name="chevron-down" size={12} />
          </button>
          {open && (
            <div ref={listRef} id={listId} className="sbar-menu" role="listbox" aria-label={t('settings.scope.project')} onKeyDown={onListKeyDown}>
              {items.map((item, i) => {
                const selected = item.value === project;
                return (
                  <button
                    key={item.value || '__all__'}
                    type="button"
                    role="option"
                    tabIndex={i === active ? 0 : -1}
                    aria-selected={selected}
                    className={`sbar-opt${selected ? ' on' : ''}`}
                    onMouseEnter={() => setActive(i)}
                    onClick={() => choose(item.value)}
                  >
                    <span className="sbar-opt-nm">{item.label}</span>
                    {item.path && <span className="sbar-opt-p">{item.path}</span>}
                  </button>
                );
              })}
            </div>
          )}
        </div>
        <span className="sbar-mac">{t('settings.scope.onThisMac')}</span>
      </div>
      {project && overrideCount > 0 && (
        <div className="sbar-r">
          <span className="sbar-ov">{t(overrideCount === 1 ? 'settings.scope.override.one' : 'settings.scope.override.other', { n: overrideCount })}</span>
          <span className="sbar-dot" aria-hidden>
            ·
          </span>
          <button type="button" className="sbar-reset" onClick={resetAllOverrides}>
            {t('settings.scope.resetAll')}
          </button>
        </div>
      )}
      <span className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {announcement}
      </span>
    </div>
  );
}

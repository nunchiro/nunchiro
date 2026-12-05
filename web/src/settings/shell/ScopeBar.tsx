// Sticky 40px Scope bar for Settings pages:
// - Project selector on Providers, Team, Projects
// - Machine selector on General, Providers, Git, Skills & hooks (hidden when 0 paired environments)
// - Remote status pills: Running (>400 ms read), Offline, Read-only (version mismatch), Removed, Uncertain (Read again)
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import type { T } from '../../i18n';
import { Icon } from '../../icons/Icon';
import { basename } from '../../tree';
import { tilde } from './Row';
import { isMachineScopedPage, isProjectScopedPage, useScope } from './scope';

function Picker({
  items,
  value,
  onSelect,
  ariaLabel,
  triggerAttr,
}: {
  items: { value: string; label: string; sub?: string }[];
  value: string;
  onSelect: (next: string) => void;
  ariaLabel: string;
  triggerAttr: 'project' | 'machine';
}) {
  const [open, setOpen] = useState(false);
  const [active, setActive] = useState(0);
  const wrapRef = useRef<HTMLDivElement>(null);
  const btnRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const listId = useId();

  const selectedIndex = Math.max(0, items.findIndex((item) => item.value === value));
  useEffect(() => {
    if (open) setActive(selectedIndex);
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

  const choose = (next: string) => {
    setOpen(false);
    if (next !== value) onSelect(next);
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

  const currentLabel = items[selectedIndex]?.label ?? value;
  const dataProp = triggerAttr === 'project' ? { 'data-scope-trigger': '' } : { 'data-machine-trigger': '' };

  return (
    <div className="sbar-wrap" ref={wrapRef}>
      <button
        ref={btnRef}
        type="button"
        className="sbar-pick"
        {...dataProp}
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={open ? listId : undefined}
        aria-label={`${ariaLabel}: ${currentLabel}`}
        onClick={() => setOpen((v) => !v)}
      >
        <span className="sbar-val">{currentLabel}</span>
        <Icon name="chevron-down" size={12} />
      </button>
      {open && (
        <div ref={listRef} id={listId} className="sbar-menu" role="listbox" aria-label={ariaLabel} onKeyDown={onListKeyDown}>
          {items.map((item, i) => {
            const selected = item.value === value;
            return (
              <button
                key={item.value || '__default__'}
                type="button"
                role="option"
                tabIndex={i === active ? 0 : -1}
                aria-selected={selected}
                className={`sbar-opt${selected ? ' on' : ''}`}
                onMouseEnter={() => setActive(i)}
                onClick={() => choose(item.value)}
              >
                <span className="sbar-opt-nm">{item.label}</span>
                {item.sub && <span className="sbar-opt-p">{item.sub}</span>}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
}

export function ScopeBar({ t, page = 'providers' }: { t: T; page?: string }) {
  const {
    project,
    setProject,
    projects,
    machine,
    setMachine,
    machines,
    machineStatus,
    rereading,
    readAgain,
    announcement,
    overrideCount,
    resetAllOverrides,
  } = useScope();

  const showProject = isProjectScopedPage(page);
  const showMachine = isMachineScopedPage(page) && (machines.length > 0 || !!machine);

  const projectItems = useMemo(
    () => [
      { value: '', label: t('shell.scope.all'), sub: '' },
      ...projects.map((p) => ({ value: p, label: basename(p), sub: tilde(p) })),
    ],
    [projects, t],
  );

  const machineItems = useMemo(
    () => [
      { value: '', label: t('settings.scope.thisMac'), sub: '' },
      ...machines.map((m) => ({
        value: m.alias,
        label: m.alias,
        sub: m.roleNote ?? (m.state === 'version_mismatch' ? t('settings.scope.readOnlyShort') : m.state === 'down' ? t('settings.scope.offlineShort') : ''),
      })),
    ],
    [machines, t],
  );

  if (!showProject && !showMachine) return null;

  return (
    <div
      className="sbar"
      role="group"
      aria-label={t('settings.scope.label')}
      data-scope={project || 'all'}
      data-machine-scope={showMachine ? machine || 'this-mac' : 'this-mac'}
      data-scope-status={showMachine && machine ? machineStatus : 'ready'}
    >
      <div className="sbar-l">
        <span className="sbar-txt">{t('settings.scope.applying')}</span>
        {showProject && (
          <Picker
            items={projectItems}
            value={project}
            onSelect={setProject}
            ariaLabel={t('settings.scope.project')}
            triggerAttr="project"
          />
        )}
        {showMachine ? (
          <>
            {showProject && <span className="sbar-txt">{t('settings.scope.on')}</span>}
            <Picker
              items={machineItems}
              value={machine}
              onSelect={setMachine}
              ariaLabel={t('settings.scope.machine')}
              triggerAttr="machine"
            />
          </>
        ) : (
          <span className="sbar-mac">{t('settings.scope.onThisMac')}</span>
        )}
        {showMachine && machine && machineStatus === 'running' && (
          <span className="sbar-pill sbar-pill-run" role="status" data-scope-pill="running">
            {t('settings.scope.running')}
          </span>
        )}
        {showMachine && machine && machineStatus === 'version_mismatch' && (
          <span className="sbar-pill sbar-pill-warn" role="status" data-scope-pill="version_mismatch">
            {t('settings.scope.mismatchReadOnly')}
          </span>
        )}
        {showMachine && machine && machineStatus === 'offline' && (
          <span className="sbar-pill sbar-pill-bad" role="status" data-scope-pill="offline">
            {t('settings.scope.offline')}
          </span>
        )}
        {showMachine && machine && machineStatus === 'removed' && (
          <span className="sbar-pill sbar-pill-bad" role="status" data-scope-pill="removed">
            {t('settings.scope.removed')}
            <button type="button" className="sbar-reset" onClick={() => setMachine('')}>
              {t('settings.scope.backToThisMac')}
            </button>
          </span>
        )}
        {showMachine && machine && machineStatus === 'uncertain' && (
          <span className="sbar-pill sbar-pill-warn" role="alert" data-scope-pill="uncertain">
            {t('settings.scope.uncertain')}
            <button type="button" className="sbar-reset" data-scope-reread disabled={rereading} aria-busy={rereading || undefined} onClick={readAgain}>
              {t('settings.scope.readAgain')}
            </button>
          </span>
        )}
      </div>
      {showProject && project && overrideCount > 0 && (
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

// One machine's detail panel: it opens inline, directly below
// the machines inside the Settings body, never as a right-side drawer over the page. Sections that do not apply are
// absent, not disabled: a `Read only` machine shows Now, Links and Connection only.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { LinkView, MachinePolicyView } from '../../api';
import { Icon } from '../../icons/Icon';
import { lineError } from '../../errors';
import { accessLabel, isTailscaleMachine, type FleetMachine } from '../../machines/fleet';
import { dotOf, StateDot } from '../../machines/MachinePill';
import { PLAIN } from '../../plainText';
import { StrokeIcon } from '../shell/NavIcon';
import { diskFree, diskLow, memTight, PLACEMENTS, stateWord, countText, type Placement } from './Overview';
import { Diagnostics, NewSessionForm, type Machine, type RowActs, type T } from './MachineRow';
import { ruleAction } from '../../machines/wire';
import { imeKey } from '../../keys';

/** The core's worker cap range (`meta::validate_max_workers`). */
const CAP_MAX = 64;
export type PolicyPatch = { display_name?: string | null; max_workers?: number | null; heavy_jobs?: number | null; placement?: Placement; pacing?: 'automatic' | 'off'; disk_low_gb?: number | null; role_note?: string | null; labels_add?: string[]; labels_remove?: string[] };
export type DetailActs = {
  set: (m: FleetMachine, patch: PolicyPatch) => Promise<boolean>;
  rename?: (m: FleetMachine, displayName: string | null) => Promise<{ ok: boolean; error?: string }>;
  when: (m: FleetMachine, action: ReturnType<typeof ruleAction>) => Promise<boolean>;
  editLink: (m: FleetMachine, link?: LinkView, from?: HTMLElement) => void;
  openProjects: () => void;
  startLocal: () => void;
};
const WHEN: Record<string, string> = { on_battery: 'machineUi.when.on_battery', low_power: 'machineUi.when.low_power', disk_low: 'machineUi.when.disk_low', memory_tight: 'machineUi.when.memory_tight', busy: 'machineUi.when.busy' };
const DEFAULT_WHEN: NonNullable<MachinePolicyView['when']> = [{ if: 'on_battery', set: { placement: 'avoid' } }, { if: 'disk_low', set: { placement: 'avoid' } }];

function Coll({ label, count, children, open: start = false }: { label: string; count?: string; children: ReactNode; open?: boolean }) {
  const [open, setOpen] = useState(start);
  return (
    <>
      <button type="button" className="mach-coll" aria-expanded={open} onClick={() => setOpen(!open)}>
        <span aria-hidden="true">{open ? '▾' : '▸'}</span>
        {label}
        {count && <em>{count}</em>}
      </button>
      {open && <div className="mach-cbody">{children}</div>}
    </>
  );
}

/** A number field with a `−` / `+` stepper; empty is the automatic value, shown as the placeholder. No presets. */
function NumberStep({ id, label, value, placeholder, min, max, busy, lower, raise, onSave, onOver }: { id: string; label: string; value: number | null | undefined; placeholder: string; min: number; max: number; busy: boolean; lower: string; raise: string; onSave: (v: number | null) => void; onOver?: (over: boolean) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = draft ?? (value == null ? '' : String(value));
  const commit = (raw: string) => {
    setDraft(null);
    const s = raw.trim();
    if (!s) return value != null && onSave(null);
    const n = Math.round(Number(s));
    if (!Number.isFinite(n) || n < min) return value != null && onSave(null);
    onOver?.(n > max); // a value above the range is corrected to the most, with the reason shown
    const v = Math.min(n, max);
    if (v !== value) onSave(v);
  };
  const step = (d: number) => {
    const base = draft !== null && draft.trim() ? Number(draft) : (value ?? 0);
    const next = base + d;
    commit(next < min ? '' : String(next));
  };
  return (
    <div className="mach-step">
      <button type="button" tabIndex={-1} aria-label={lower} disabled={busy || value == null} aria-busy={busy || undefined} onClick={() => step(-1)}>−</button>
      <input {...PLAIN} id={id} type="number" inputMode="numeric" min={min} max={max} aria-label={label} placeholder={placeholder} disabled={busy} value={shown} onChange={(e) => setDraft(e.target.value)} onBlur={() => draft !== null && commit(draft)} onKeyDown={(e) => e.key === 'Enter' && !e.nativeEvent.isComposing && (e.preventDefault(), commit(shown))} />
      <button type="button" tabIndex={-1} aria-label={raise} disabled={busy} aria-busy={busy || undefined} onClick={() => step(1)}>+</button>
    </div>
  );
}

function Labels({ t, m, busy, acts }: { t: T; m: FleetMachine; busy: boolean; acts: DetailActs }) {
  const [adding, setAdding] = useState<string | null>(null);
  const labels = m.policy?.labels ?? [];
  const add = () => {
    const v = (adding ?? '').trim();
    setAdding(null);
    if (v && !labels.includes(v)) void acts.set(m, { labels_add: [v] });
  };
  return (
    <div className="mach-labels">
      {labels.map((l) => (
        <span className="mach-lab" key={l}>{l}<button type="button" aria-label={t('machineUi.labelRemove', { label: l })} disabled={busy} onClick={() => void acts.set(m, { labels_remove: [l] })}>×</button></span>
      ))}
      {adding === null ? (
        <button type="button" className="machine-btn" aria-label={t('machineUi.labelAdd')} disabled={busy} onClick={() => setAdding('')}>+</button>
      ) : (
        <input {...PLAIN} className="sinp" autoFocus maxLength={32} aria-label={t('machineUi.labelNew')} placeholder={t('machineUi.labelExample')} value={adding} onChange={(e) => setAdding(e.target.value)} onBlur={add} onKeyDown={(e) => (imeKey(e) ? e.key === 'Escape' && e.stopPropagation() : e.key === 'Enter' && (e.preventDefault(), add()))} />
      )}
    </div>
  );
}

export function MachineDetail({ t, m, list, links, busy, acts, projects, row, rowActs, renderConnection, connectionOpen }: { t: T; m: FleetMachine; list: FleetMachine[]; links: LinkView[]; busy: boolean; acts: DetailActs; projects: string[]; row?: Machine; rowActs?: RowActs; renderConnection?: (hideError: boolean) => ReactNode; connectionOpen?: boolean }) {
  const [over, setOver] = useState(false);
  const [role, setRole] = useState<string | null>(null);
  const [nameDraft, setNameDraft] = useState<string | null>(null);
  const [renameError, setRenameError] = useState('');
  const [starting, setStarting] = useState(false);
  const [tested, setTested] = useState<boolean | null>(null);
  const [more, setMore] = useState(false);
  const [diagOpen, setDiagOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const nameInputRef = useRef<HTMLInputElement>(null);
  const savedDisplayName = m.policy?.display_name?.trim() ?? '';
  const defaultName = m.local ? (m.defaultName || t('machinesAccess.thisMac')) : (m.alias ?? '');
  const dirtyName = nameDraft !== null && nameDraft.trim() !== savedDisplayName;
  const startRename = () => {
    setNameDraft(savedDisplayName);
    setRenameError('');
    requestAnimationFrame(() => {
      nameInputRef.current?.focus();
      nameInputRef.current?.select();
    });
  };
  const commitRename = async (raw: string) => {
    const trimmed = raw.trim();
    if (trimmed === savedDisplayName) {
      setNameDraft(null);
      setRenameError('');
      return;
    }
    const next = trimmed || null;
    if (acts.rename) {
      const res = await acts.rename(m, next);
      if (res.ok) {
        setNameDraft(null);
        setRenameError('');
      } else {
        setRenameError(res.error || t('machineUi.renameFailed'));
      }
      return;
    }
    try {
      const ok = await acts.set(m, { display_name: next });
      if (ok) {
        setNameDraft(null);
        setRenameError('');
      } else {
        setRenameError(t('machineUi.renameFailed'));
      }
    } catch (e) {
      setRenameError(lineError(t, e));
    }
  };
  const closeMenu = (refocus = false) => {
    setMore(false);
    if (refocus) moreBtnRef.current?.focus();
  };
  useEffect(() => {
    if (!more) return;
    const onDown = (e: PointerEvent) => {
      if (!menuRef.current?.contains(e.target as Node)) setMore(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.isComposing) {
        e.preventDefault();
        e.stopPropagation();
        closeMenu(true);
      }
    };
    document.addEventListener('pointerdown', onDown);
    document.addEventListener('keydown', onKey, true);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      document.removeEventListener('keydown', onKey, true);
    };
  }, [more]);
  const wl = list.some((x) => !x.local && !x.readOnly);
  const h = m.health;
  const off = !m.online;
  const dash = '—';
  const limit = Math.min(CAP_MAX, h?.capacity.limit ?? CAP_MAX);
  const room = h?.capacity.suggested;
  const disk = diskFree(m);
  const pct = h?.health.power?.source === 'battery' ? h.health.power.pct : null;
  const cores = h?.hw.cores ?? 0;
  const heavyAuto = Math.max(1, Math.floor(cores / 5));
  const mine = m.local ? links : links.filter((l) => l.alias === m.alias || l.to === m.alias || l.from === m.alias);
  const peerLink = !m.local ? links.find((l) => (l.alias === m.alias || l.to === m.alias) && l.editable !== false) : undefined;
  const isTs = !m.local && isTailscaleMachine({ linkTransport: peerLink?.transport, transport: row?.transport, host: row?.host, savedHost: row?.saved?.host, alias: m.alias });
  const rules = m.policy?.when ?? DEFAULT_WHEN;
  const inFolders = projects.filter((p) => m.projects[p]).length;
  const connState = row?.channel?.state ?? m.channel?.state ?? (m.online ? 'up' : 'down');
  const unknown = t('machines.unknown');
  const diagTime = row?.channel?.since_ms ? new Date(row.channel.since_ms).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' }) : unknown;
  const cell = (label: string, value: ReactNode, tone = '') => <div><dt>{label}</dt><dd className={tone}>{value}</dd></div>;
  return (
    <article className="mach-detail" data-machine-detail={m.id} data-machine={!m.local ? (m.alias ?? undefined) : undefined} aria-label={t('machineUi.detailOf', { name: m.name })}>
      <header className="mach-dh">
        <StrokeIcon name="server" />
        <h3>{m.name}</h3>
        {m.local
          ? (m.name !== t('machinesAccess.thisMac') && <span className="mach-chip mut" data-local-badge="">{t('machinesAccess.thisMac')}</span>)
          : <span className="mach-quiet mono">{m.alias}</span>}
        <span className="mach-quiet"><StateDot state={dotOf(m)} /> {stateWord(t, m)}</span>
        {!m.local && m.online && m.channel?.latency_ms != null && <span className={`mach-quiet mono${m.channel.latency_ms > 500 ? ' warn' : ''}`}>{t('machines.v25.ms', { ms: m.channel.latency_ms })}</span>}
        {m.updating && <span className="mach-chip acc">{t('machineUi.updatingAccess')}</span>}
        <div className="mach-dh-acts">
          {!m.readOnly && m.online && (m.local || row) && (
            <button
              type="button"
              className="machine-btn primary"
              aria-expanded={!m.local ? starting : undefined}
              disabled={busy}
              onClick={() => {
                if (m.local) { acts.startLocal(); return; }
                setStarting(!starting);
              }}
            >
              {t('machinesAccess.newHere')}
            </button>
          )}
          {!m.local && m.alias && (
            <button
              type="button"
              className="machine-btn"
              disabled={busy}
              aria-busy={busy || undefined}
              onClick={() => void rowActs?.status(m.alias!, false).then((r) => r && setTested(r.channel?.state === 'up'))}
            >
              {t('machines.test')}
            </button>
          )}
          {!m.local && m.alias && (
            <div
              className="mach-menu-wrap"
              ref={menuRef}
              onBlur={(e) => {
                if (more && !busy && !menuRef.current?.contains(e.relatedTarget as Node | null)) setMore(false);
              }}
            >
              <button
                ref={moreBtnRef}
                type="button"
                className="machine-btn mach-more-btn"
                aria-label={t('machinesAccess.more')}
                title={t('machinesAccess.more')}
                aria-expanded={more}
                onClick={() => setMore(!more)}
              >
                <Icon name="kebab-horizontal" size={14} />
              </button>
              {more && (
                <div className="mach-menu">
                  <button type="button" className="mach-menu-item" disabled={busy} aria-busy={busy || undefined} onClick={() => { closeMenu(true); void rowActs?.status(m.alias!, true); }}>
                    {t(connState === 'up' ? 'machines.reconnect' : 'machines.connect')}
                  </button>
                  {row && (
                    <button
                      type="button"
                      className="mach-menu-item"
                      aria-expanded={diagOpen}
                      aria-controls={diagOpen ? `diag-${row.machine}` : undefined}
                      disabled={busy}
                      aria-busy={busy || undefined}
                      onClick={() => {
                        const next = !diagOpen;
                        setDiagOpen(next);
                        if (next) void rowActs?.status(row.machine, false);
                      }}
                    >
                      {t('machines.v25.diagnostics')}{diagOpen && <span aria-hidden="true"> ▾</span>}
                    </button>
                  )}
                  {row && (
                    <button type="button" className="mach-menu-item" disabled={busy} aria-busy={busy || undefined} onClick={() => { closeMenu(true); rowActs?.terminal(row); }}>
                      {t('machines.terminal')}
                    </button>
                  )}
                  {row && (
                    <button type="button" className="mach-menu-item" disabled={busy} aria-busy={busy || undefined} onClick={() => { closeMenu(true); rowActs?.edit(row.machine, false); }}>
                      {t('machinesAccess.editAddress')}
                    </button>
                  )}
                  <button type="button" className="mach-menu-item" disabled={busy} aria-busy={busy || undefined} onClick={() => { closeMenu(false); startRename(); }}>
                    {t('machineUi.rename')}
                  </button>
                  <hr className="mach-menu-sep" />
                  <button type="button" className="mach-menu-item danger" disabled={busy} aria-busy={busy || undefined} onClick={() => { closeMenu(true); rowActs?.remove(m.alias!); }}>
                    {t('machines.remove')}
                  </button>
                </div>
              )}
            </div>
          )}
        </div>
      </header>
      {starting && !m.local && !m.readOnly && m.online && row && rowActs && <NewSessionForm m={row} t={t} onStart={rowActs.start} />}
      {tested !== null && <p role="status" className={`machine-probe ${tested ? 'ok' : 'bad'}`}><span aria-hidden="true">{tested ? '✓ ' : '⚠ '}</span>{t(tested ? 'machines.reachable' : 'machines.notReachable')}</p>}
      {diagOpen && row && <Diagnostics m={row} t={t} time={diagTime} />}
      <section className="mach-ds" aria-label={t('machineUi.now')}>
        <h4>{t('machineUi.now')}</h4>
        <dl className="mach-now">
          {cell(t('machineUi.cell.workers'), off ? dash : countText(t, m))}
          {cell(t('machineUi.cell.memory'), off || !h ? dash : `${t(memTight(m) ? 'machineUi.tight' : 'machineUi.normal')}${h.health.memory.free_pct != null ? ` · ${t('machineUi.pctFree', { n: h.health.memory.free_pct })}` : ''}`, memTight(m) ? 'warn' : '')}
          {cell(t('machineUi.cell.heavy'), off || !h ? dash : t('machineUi.heavyNow', { running: h.heavy.running, waiting: h.heavy.waiting }))}
          {cell(t('machineUi.cell.disk'), off || !disk ? dash : t('machineUi.free', { size: disk }), diskLow(m) ? 'warn' : '')}
          {cell(t('machineUi.cell.power'), off || !h?.health.power ? dash : pct != null ? t('machineUi.battery', { pct }) : t('machineUi.adapter'))}
          {cell(t('machineUi.cell.other'), off || !h || h.health.cpu.idle_cores == null ? dash : t('machineUi.coresBusy', { n: Math.max(0, Math.round(cores - h.health.cpu.idle_cores)), of: cores }))}
        </dl>
      </section>
      <section className="mach-ds" aria-label={t('machineUi.displayName')}>
        <div className="mach-frow">
          <label htmlFor={`dn-${m.id}`}>{t('machineUi.displayName')}</label>
          <input
            {...PLAIN}
            ref={nameInputRef}
            id={`dn-${m.id}`}
            className="sinp"
            maxLength={80}
            placeholder={defaultName}
            disabled={busy}
            value={nameDraft ?? savedDisplayName}
            onChange={(e) => { setNameDraft(e.target.value); setRenameError(''); }}
            onKeyDown={(e) => {
              if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
              if (e.key === 'Enter') {
                e.preventDefault();
                void commitRename(nameDraft ?? savedDisplayName);
              } else if (e.key === 'Escape' && nameDraft !== null) {
                e.preventDefault();
                e.stopPropagation();
                setNameDraft(null);
                setRenameError('');
              }
            }}
          />
          {dirtyName && (
            <>
              <button type="button" className="machine-btn primary" disabled={busy} onClick={() => void commitRename(nameDraft!)}>
                {t('machineUi.save')}
              </button>
              <button type="button" className="machine-btn" disabled={busy} onClick={() => { setNameDraft(null); setRenameError(''); }}>
                {t('machines.cancel')}
              </button>
            </>
          )}
          {!dirtyName && savedDisplayName && (
            <button type="button" className="mach-link" disabled={busy} onClick={() => void commitRename('')}>
              {t('machineUi.resetName')}
            </button>
          )}
        </div>
        {renameError && <p className="mach-help bad" role="alert">{renameError}</p>}
      </section>
      {m.readOnly && <p className="mach-note"><StrokeIcon name="eye" size={12} /> {t('machineUi.readOnlyLine', { name: m.name })}</p>}
      {!m.readOnly && (
        <section className="mach-ds" aria-label={t('machineUi.capacity')}>
          <h4>{t('machineUi.capacity')}</h4>
          <div className="mach-frow">
            <label htmlFor={`mw-${m.id}`}>{t('machines.maxWorkers')}</label>
            <NumberStep id={`mw-${m.id}`} label={t('machines.maxWorkers')} value={m.max} placeholder={t('machineUi.automatic')} min={1} max={limit} busy={busy} lower={t('machineUi.lowerMax')} raise={t('machineUi.raiseMax')} onOver={setOver} onSave={(v) => void acts.set(m, { max_workers: v })} />
          </div>
          <p className="mach-help" data-max-help="">
            {m.max == null ? t('machineUi.capAuto', { room: room ?? dash }) : t('machineUi.capSet', { n: m.max })}
            {m.local && m.max != null && ` ${t('machineUi.ownNever')}`}
            {' '}{t('machineUi.capInterim')}
          </p>
          {over && <p className="mach-help warn" role="status">{t('machineUi.capMax', { n: limit })}</p>}
          {m.max != null && <button type="button" className="mach-link" disabled={busy} onClick={() => void acts.set(m, { max_workers: null })}>{t('machineUi.capReset')}</button>}
        </section>
      )}
      {!m.readOnly && wl && (
        <section className="mach-ds" aria-label={t('machineUi.useForNew')}>
          <h4>{t('machineUi.useForNew')}</h4>
          <div className="mach-seg" role="radiogroup" aria-label={t('machineUi.useForNew')}>
            {PLACEMENTS.map((p) => <button key={p} type="button" role="radio" aria-checked={(m.policy?.placement ?? 'normal') === p} disabled={busy} onClick={() => void acts.set(m, { placement: p })}>{t(`machines.placement.${p}`)}</button>)}
          </div>
          <p className="mach-help">{t(`machineUi.placeHelp.${m.policy?.placement ?? 'normal'}`)}</p>
          <div className="mach-frow"><span>{t('machineUi.labels')}</span><Labels t={t} m={m} busy={busy} acts={acts} /></div>
          <div className="mach-frow">
            <label htmlFor={`role-${m.id}`}>{t('machines.roleNote')}</label>
            <input {...PLAIN} id={`role-${m.id}`} className="sinp" maxLength={80} placeholder={t('machineUi.rolePlaceholder')} disabled={busy} value={role ?? m.policy?.role_note ?? ''} onChange={(e) => setRole(e.target.value)} onBlur={() => { if (role !== null && role.trim() !== (m.policy?.role_note ?? '')) void acts.set(m, { role_note: role.trim() || null }); setRole(null); }} onKeyDown={(e) => (imeKey(e) ? e.key === 'Escape' && e.stopPropagation() : e.key === 'Enter' && e.currentTarget.blur())} />
          </div>
          <p className="mach-help">{t('machineUi.leadReads')}</p>
        </section>
      )}
      {!m.readOnly && (wl || !m.local) && (
        <Coll label={t('machineUi.adjust')} count={t('machineUi.rules', { n: rules.length })}>
          {rules.map((r, i) => (
            <div className="mach-rule" key={`${r.if}-${i}`}>
              <span>{WHEN[r.if] ? t(WHEN[r.if] as Parameters<T>[0]) : r.if}</span>
              <span aria-hidden="true">→</span>
              <span>{r.set.placement ? t('machineUi.thenPlace', { place: t(`machines.placement.${r.set.placement as Placement}`) }) : r.set.heavy_jobs != null ? t('machineUi.thenHeavy', { n: r.set.heavy_jobs }) : r.set.max_workers != null ? t('machineUi.thenMax', { n: r.set.max_workers }) : ''}</span>
              <button type="button" className="machine-btn" aria-label={t('machineUi.ruleDelete', { rule: WHEN[r.if] ? t(WHEN[r.if] as Parameters<T>[0]) : r.if })} disabled={busy} onClick={() => void acts.when(m, ruleAction('remove', i))}>×</button>
            </div>
          ))}
          <button type="button" className="mach-link" disabled={busy} onClick={() => void acts.when(m, ruleAction('reset'))}>{t('machineUi.rulesReset')}</button>
          <p className="mach-help">{t('machineUi.rulesOnlyReduce')}</p>
        </Coll>
      )}
      {!m.readOnly && (
        <Coll label={t('machineUi.advanced')}>
          <div className="mach-frow">
            <label htmlFor={`hj-${m.id}`}>{t('machineUi.heavy')}</label>
            <NumberStep id={`hj-${m.id}`} label={t('machineUi.heavy')} value={m.policy?.heavy_jobs} placeholder={t('machineUi.automaticNow', { n: heavyAuto })} min={1} max={64} busy={busy} lower={t('machineUi.lowerHeavy')} raise={t('machineUi.raiseHeavy')} onSave={(v) => void acts.set(m, { heavy_jobs: v })} />
          </div>
          <p className="mach-help">{t('machineUi.heavyHelp')}</p>
          <div className="mach-frow">
            <span>{t('machineUi.pacing')}</span>
            <div className="mach-seg" role="radiogroup" aria-label={t('machineUi.pacing')}>
              {(['automatic', 'off'] as const).map((p) => <button key={p} type="button" role="radio" aria-checked={(m.policy?.pacing ?? 'automatic') === p} disabled={busy} onClick={() => void acts.set(m, { pacing: p })}>{t(p === 'off' ? 'machineUi.off' : 'machineUi.automatic')}</button>)}
            </div>
          </div>
          <p className="mach-help">{t('machineUi.pacingHelp')}</p>
          <div className="mach-frow">
            <label htmlFor={`dm-${m.id}`}>{t('machineUi.diskMark')}</label>
            <NumberStep id={`dm-${m.id}`} label={t('machineUi.diskMark')} value={m.policy?.disk_low_gb} placeholder={t('machineUi.diskMarkAuto')} min={1} max={10000} busy={busy} lower={t('machineUi.lowerDisk')} raise={t('machineUi.raiseDisk')} onSave={(v) => void acts.set(m, { disk_low_gb: v })} />
          </div>
        </Coll>
      )}
      {mine.length > 0 && (
        <Coll label={t('machineUi.links')} count={t('machineUi.linksCount', { out: mine.filter((l) => l.editable !== false).length, in: mine.filter((l) => l.editable === false).length })}>
          <ul className="mach-links">
            {mine.map((l) => (
              <li key={`${l.from}>${l.to}`}>
                <button type="button" className="mach-link" onClick={(e) => acts.editLink(list.find((x) => x.alias === l.to) ?? m, l, e.currentTarget)}>
                  {l.editable === false ? l.from : t('machinesAccess.thisMac')} → {l.to} · {accessLabel(t, l.access)}
                  {l.editable === false && ` · ${t('machineUi.setOn', { machine: l.from })}`}
                </button>
              </li>
            ))}
          </ul>
        </Coll>
      )}
      {m.local && <p className="mach-help">{t('machineUi.localAccess')}</p>}
      {!m.local && (
        <Coll label={t('machineUi.connection')} count={m.alias ?? undefined} open={connectionOpen}>
          <p className="mach-help">
            {t('machineUi.projectsHere', { n: inFolders, of: projects.length })}{' '}
            <button type="button" className="mach-link" onClick={acts.openProjects}>{t('machineUi.openProjects')}</button>
          </p>
          {m.readOnly
            ? <>
                <dl className="machine-kv">
                  <dt>{t('machineUi.transport')}</dt>
                  <dd>{isTs ? 'Tailscale' : 'SSH'}{m.online && m.channel?.latency_ms != null ? ` · ${t('machines.v25.ms', { ms: m.channel.latency_ms })}` : ''}</dd>
                </dl>
                <p className="mach-help mono">{`ssh ${m.alias}`}</p>
              </>
            : renderConnection?.(diagOpen)}
        </Coll>
      )}
    </article>
  );
}


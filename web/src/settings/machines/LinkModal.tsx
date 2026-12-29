// The `Link <A> to <B>` modal: one component for a new and an existing link. Two fields
// (`Machine`, a 5-level `Access`), a read-only check block that previews the found folders before the click (owner
// decision 3: consent is visible when it is given), and one clean click on `Link` or `Save`. No hold button.
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { CoreClient, FolderProbeResult, HealthSnapshot, LinkAccess, LinkView } from '../../api';
import { ResizeFrame } from '../../chrome/ResizeHandles';
import { rawError, ErrorLine } from '../../errors';
import { accessLabel, isTailscaleTransport, type FleetMachine } from '../../machines/fleet';
import { PLAIN } from '../../plainText';
import { useScope } from '../shell/scope';
import { StrokeIcon } from '../shell/NavIcon';
import { FixCommand, isHostKeyChanged, isHostKeyUnknown, sshPlain, SshError, type Alias, type T } from './MachineRow';
import { machineCall, policyCall, remoteCall } from '../../machines/wire';
import { once } from '../../once';

const LEVELS: LinkAccess[] = ['read-only', 'approval-required', 'auto-accept-edits', 'auto', 'full-access'];
const HELP: Record<LinkAccess, Parameters<T>[0]> = {
  'read-only': 'machineUi.help.read-only',
  'approval-required': 'machineUi.help.approval-required',
  'auto-accept-edits': 'machineUi.help.auto-accept-edits',
  auto: 'machineUi.help.auto',
  'full-access': 'machineUi.help.full-access',
};
const FOCUSABLE = 'a[href], button:not(:disabled), input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])';
type Check = { health?: HealthSnapshot; found: Record<string, string[]>; error?: string } | null;

export function LinkModal({ core, t, list, aliases, projects, allowFull, edit, onDone, onClose, onOther, openApprovals }: {
  core: CoreClient;
  t: T;
  list: FleetMachine[];
  aliases: Alias[];
  projects: string[];
  allowFull: boolean;
  /** An existing link (from an arrow, its chip or a Links row): `Machine` is fixed. */
  edit?: { machine: FleetMachine; link?: LinkView };
  onDone: (text: string) => void;
  onClose: () => void;
  /** `Other address…`: the address form (host, user, port, a share link and its Test), then this modal's access. */
  onOther: () => void;
  openApprovals: () => void;
}) {
  const { nameOf } = useScope();
  const known = new Set(list.map((m) => m.alias).filter(Boolean));
  const cands = aliases.filter((a) => !known.has(a.name));
  const [filter, setFilter] = useState('');
  const [user, setUser] = useState('');
  const [to, setTo] = useState(edit ? `m:${edit.machine.alias}` : '');
  const remote = edit?.link?.editable === false;
  const orig = edit ? (edit.link?.access ?? edit.machine.access ?? 'approval-required') : null;
  const [access, setAccess] = useState<LinkAccess>(orig ?? 'approval-required');
  const [check, setCheck] = useState<Check>(null);
  const [checkSeq, setCheckSeq] = useState(0);
  const [waited, setWaited] = useState(false);
  const [unlink, setUnlink] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const root = useRef<HTMLDivElement>(null);
  const prevProbe = useRef<{ target?: string; user?: string; seq: number }>({ seq: 0 });
  const needle = filter.trim().toLowerCase();
  const filteredCands = needle
    ? cands.filter((c) => `${c.name} ${c.host ?? ''} ${c.tailscale_ip ?? ''}`.toLowerCase().includes(needle))
    : cands;
  const sshCands = filteredCands.filter((c) => c.source !== 'tailscale');
  const tsCands = filteredCands.filter((c) => c.source === 'tailscale');
  const cand = to.startsWith('cand:') ? cands.find((c) => c.name === to.slice(5)) : undefined;
  const candIsTailscale = !!cand && (cand.source === 'tailscale' || isTailscaleTransport(cand.transport));
  // The alias the link is made under, and how ssh reaches it.
  const target = edit
    ? { alias: edit.machine.alias!, host: undefined as string | undefined, user: undefined as string | undefined, port: undefined as number | undefined }
    : cand
      ? { alias: cand.name, host: cand.host, user: user.trim() || undefined, port: undefined as number | undefined }
      : null;
  const probeTarget = cand?.source === 'tailscale' ? (target?.host || target?.alias) : target?.alias;
  const probeUser = cand?.source === 'tailscale' ? target?.user : undefined;
  const name = edit ? edit.machine.name : cand ? cand.name : '…';
  const fullLocked = !allowFull;
  // The check: Health and FolderProbe through the core's remote wrapper; it saves nothing and creates no channel/routes.
  useEffect(() => {
    setCheck(null);
    setWaited(false);
    if (!target || !probeTarget || remote || edit) return;
    let live = true;
    const prev = prevProbe.current;
    const debounceMs = prev.target === probeTarget && prev.seq === checkSeq && prev.user !== probeUser ? 400 : 0;
    prevProbe.current = { target: probeTarget, user: probeUser, seq: checkSeq };
    let wait: ReturnType<typeof setTimeout> | null = null;
    const run = async () => {
      wait = setTimeout(() => live && setWaited(true), 5000);
      const got: NonNullable<Check> = { found: {} };
      try {
        const h = (await remoteCall(core, probeTarget, 'health', {}, probeUser)) as { health: HealthSnapshot };
        got.health = h.health;
        const f = (await machineCall(core, 'project_folders')) as { origins?: Record<string, string> };
        const origins = Object.entries(f.origins ?? {}).filter(([p]) => projects.includes(p));
        if (origins.length) {
          const r = (await remoteCall(core, probeTarget, 'folder_probe', { repos: [...new Set(origins.map(([, o]) => o))], hints: [] }, probeUser)) as { probe: FolderProbeResult };
          for (const [p, o] of origins) got.found[p] = r.probe.matches[o] ?? [];
        }
      } catch (e) {
        got.error = rawError(e as Error);
      }
      if (live) setCheck(got);
    };
    const start = debounceMs > 0 ? setTimeout(() => void run(), debounceMs) : null;
    if (!start) void run();
    return () => {
      live = false;
      if (start) clearTimeout(start);
      if (wait) clearTimeout(wait);
    };
  }, [core, probeTarget, probeUser, checkSeq, remote, edit]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => root.current?.querySelector<HTMLElement>('[aria-checked="true"]:not(:disabled), select, button')?.focus(), []);
  const ready = !!target && (edit ? access !== orig : !!check || waited || (cand?.source === 'tailscale' && user.trim().length > 0));
  const go = async () => {
    if (!target || busy) return;
    setBusy(true);
    setError('');
    try {
      // Every checked project goes, also with 0 or 2+ folders found: the core saves `Not found` and `Several` notes for
      // those and maps only a single match. A `Read only` link maps no folder, so it sends none.
      const found = access === 'read-only' ? {} : (check?.found ?? {});
      const mapped = Object.values(found).filter((v) => v.length === 1).length;
      const action: Record<string, unknown> = {
        to: target.alias,
        ...(target.host && target.host !== target.alias ? { host: target.host } : {}),
        ...(target.user ? { user: target.user } : {}),
        ...(target.port ? { port: target.port } : {}),
        ...(candIsTailscale ? { transport: 'ssh+tailscale' } : {}),
        access,
      };
      if (!edit && Object.keys(found).length) action.preview_folders = found;
      await policyCall(core, 'link', action);
      onDone(edit || access === 'read-only' ? t('machineUi.saved', { name, access: accessLabel(t, access) }) : t('machineUi.linked', { n: mapped }));
    } catch (e) {
      setError(rawError(e as Error));
    } finally {
      setBusy(false);
    }
  };
  const doUnlink = async () => {
    setBusy(true);
    try {
      await policyCall(core, 'unlink', { to: edit!.machine.alias });
      onDone(t('machineUi.unlinked'));
    } catch (e) {
      setError(rawError(e as Error));
    } finally {
      setBusy(false);
    }
  };
  // aria-modal does not stop Tab from reaching the page behind: wrap at both ends, as chrome/Overlay.tsx does. A Tab that
  // an inner control already took (defaultPrevented) is left alone.
  const trap = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Tab' || e.defaultPrevented) return;
    const p = root.current!;
    const all = [...p.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((x) => x.tabIndex >= 0 && x.checkVisibility());
    if (!all.length) return e.preventDefault();
    const at = document.activeElement ?? document.body;
    const side = e.shiftKey ? Node.DOCUMENT_POSITION_PRECEDING : Node.DOCUMENT_POSITION_FOLLOWING;
    if (!p.contains(at) || !all.some((x) => x !== at && at.compareDocumentPosition(x) & side)) (e.preventDefault(), all[e.shiftKey ? all.length - 1 : 0].focus());
  };
  const lowering = edit && access === 'read-only' && orig !== 'read-only' && edit.machine.active > 0;
  return (
    <div className="rmscrim">
      <ResizeFrame name="link-machine" min={{ w: 380, h: 200 }}>
        <div ref={root} className="mach-modal" role="dialog" aria-modal="true" aria-label={t('machineUi.linkTitle', { from: remote ? edit!.link!.from : t('machinesAccess.thisMac'), to: name })} onKeyDown={(e) => (trap(e), e.key === 'Escape' && !e.nativeEvent.isComposing && (e.preventDefault(), onClose()))}>
          <h2>{t('machineUi.linkTitle', { from: remote ? edit!.link!.from : t('machinesAccess.thisMac'), to: name })}</h2>
          {remote && <p className="mach-note">{t('machineUi.remoteLink', { machine: edit!.link!.from })}</p>}
          <div className="mach-frow">
            <label htmlFor="link-machine">{t('machineUi.machine')}</label>
            {edit ? (
              <span className="mach-fixed">{edit.machine.name} <span className="mono">· {edit.machine.alias}</span></span>
            ) : (
              <div className="mach-link-picker">
                {cands.length > 0 && (
                  <input
                    {...PLAIN}
                    type="search"
                    className="sinp"
                    aria-label={t('machineUi.filterMachines')}
                    placeholder={t('machineUi.filterMachines')}
                    value={filter}
                    onChange={(e) => setFilter(e.target.value)}
                  />
                )}
                <select id="link-machine" className="sinp" value={to} onChange={(e) => { if (e.target.value === 'other') { onOther(); } else { setTo(e.target.value); setUser(''); } }}>
                  <option value="">{t('machineUi.chooseMachine')}</option>
                  {sshCands.length > 0 && (
                    <optgroup label={t('machineUi.foundSsh')}>
                      {sshCands.map((c) => (
                        <option key={c.name} value={`cand:${c.name}`}>
                          {`${c.host && c.host !== c.name ? `${c.name} · ${c.host}` : c.name}${isTailscaleTransport(c.transport) ? ' · Tailscale' : ''}`}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  {tsCands.length > 0 && (
                    <optgroup label={t('machineUi.foundTailscale')}>
                      {tsCands.map((c) => (
                        <option key={c.name} value={`cand:${c.name}`}>
                          {`${c.host && c.host !== c.name ? `${c.name} · ${c.host}` : c.name}${c.online === false ? ` · ${t('machineUi.state.offline')}` : ''}`}
                        </option>
                      ))}
                    </optgroup>
                  )}
                  <option value="other">{t('machineUi.otherAddress')}</option>
                </select>
                {candIsTailscale && (
                  <span className="mach-link-meta">
                    <span className="mach-chip mut" data-tailscale-badge="">{t('machineUi.tailscale')}</span>
                    {cand?.host && <span className="mach-quiet mono">{cand.host}</span>}
                    {cand?.tailscale_ip && cand.tailscale_ip !== cand.host && <span className="mach-quiet mono">{cand.tailscale_ip}</span>}
                  </span>
                )}
              </div>
            )}
          </div>
          {!edit && cand?.source === 'tailscale' && (
            <div className="mach-frow">
              <label htmlFor="link-user">{t('machineUi.linkUser')}</label>
              <input
                {...PLAIN}
                id="link-user"
                className="sinp mono"
                maxLength={64}
                placeholder={t('machines.user')}
                disabled={busy}
                value={user}
                onChange={(e) => setUser(e.target.value)}
              />
            </div>
          )}
          <div className="mach-frow">
            <span id="link-access">{t('machineUi.access')}</span>
            <div className="mach-seg acc" role="radiogroup" aria-labelledby="link-access">
              {LEVELS.map((a) => {
                const locked = a === 'full-access' && fullLocked;
                return (
                  <button key={a} type="button" role="radio" aria-checked={access === a} disabled={remote || locked} title={locked ? t('machineUi.fullLocked') : undefined} onClick={() => setAccess(a)}>
                    {a === 'read-only' && <StrokeIcon name="eye" size={12} />}
                    {locked && <StrokeIcon name="lock" size={12} />}
                    {accessLabel(t, a)}
                  </button>
                );
              })}
            </div>
          </div>
          <p className="mach-help">{t(HELP[access], { machine: name })}</p>
          {!remote && fullLocked && <p className="mach-help"><button type="button" className="mach-link" onClick={openApprovals}>{t('machineUi.fullLocked')}</button></p>}
          {!remote && !fullLocked && access === 'full-access' && <p className="mach-help warn">{t('machineUi.fullWarn', { from: t('machinesAccess.thisMac'), to: name })}</p>}
          {lowering && <p className="mach-help warn">{t('machineUi.lowerRo', { n: edit!.machine.active, machine: name })}</p>}
          {!remote && !edit && target && (
            <div className="mach-check" aria-live="polite">
              {!check ? (
                <p>{t('machineUi.checking', { machine: name })}</p>
              ) : check.error ? (
                isHostKeyUnknown(check.error) ? (
                  <>
                    <p>{t('machineUi.checkHostKeyUnknown')}</p>
                    <FixCommand
                      t={t}
                      text={t('machineUi.checkTrustOnce')}
                      command={
                        cand?.source === 'tailscale'
                          ? `ssh ${target.user ? `${target.user}@` : ''}${target.host || target.alias}`
                          : `ssh ${target.alias}`
                      }
                    />
                    <p>
                      <button type="button" className="machine-btn" onClick={() => setCheckSeq((n) => n + 1)}>
                        {t('machineUi.checkAgain')}
                      </button>
                    </p>
                  </>
                ) : isHostKeyChanged(check.error) ? (
                  <>
                    <p className="mach-help warn" role="alert"><SshError t={t} text={check.error} /></p>
                    <p>
                      <button type="button" className="machine-btn" onClick={() => setCheckSeq((n) => n + 1)}>
                        {t('machineUi.checkAgain')}
                      </button>
                    </p>
                  </>
                ) : (
                  <>
                    <p>{sshPlain(t, check.error) ? <SshError t={t} text={check.error} /> : t('machineUi.checkFailed')}</p>
                    <p>
                      <button type="button" className="machine-btn" onClick={() => setCheckSeq((n) => n + 1)}>
                        {t('machineUi.checkAgain')}
                      </button>
                    </p>
                  </>
                )
              ) : (
                <>
                  <p>{t('machineUi.checked', { version: check.health?.machine.nunchiro ?? '—', ram: check.health?.hw.ram_gb ?? '—', cores: check.health?.hw.cores ?? '—' })}</p>
                  <p>
                    {t('machineUi.foldersFound')}{' '}
                    {projects.length === 0 ? '—' : projects.map((p, i) => (
                      <span key={p}>{i > 0 && ' · '}<b>{nameOf(p)}</b> {check.found[p]?.length ? <span className="mono">{check.found[p]!.join(', ')}</span> : t('machineUi.notFound')}</span>
                    ))}
                  </p>
                  {access !== 'read-only' && <p className="mach-help">{t('machineUi.checkHint')}</p>}
                </>
              )}
            </div>
          )}
          <ErrorLine t={t} error={error} className="" foreign />
          <div className="mach-mf">
            {unlink ? (
              <>
                <span>{t('machineUi.unlinkAsk')}</span>
                <button type="button" className="btn" onClick={() => setUnlink(false)}>{t('machineUi.keep')}</button>
                <button type="button" className="btn danger" disabled={busy} onClick={once(doUnlink)}>{t('machineUi.unlink')}</button>
              </>
            ) : remote ? (
              <button type="button" className="btn" onClick={onClose}>{t('machines.shareClose')}</button>
            ) : (
              <>
                {edit && <button type="button" className="btn mach-unlink" onClick={() => setUnlink(true)}>{t('machineUi.unlink')}</button>}
                <button type="button" className="btn" onClick={onClose}>{t('machines.cancel')}</button>
                <button type="button" className="btn primary" disabled={!ready || busy} aria-busy={busy || undefined} onClick={() => void go()}>{t(edit ? 'machineUi.save' : 'machineUi.link')}</button>
              </>
            )}
          </div>
        </div>
      </ResizeFrame>
    </div>
  );
}

import { useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import type { CoreClient, LocalMachineInfo } from '../../api';
import { MACHINES_CHANGED_EVENT } from '../shell/scope';
import '../accounts/accounts.css';
import './machines.css';
import { Icon } from '../../icons/Icon';
import { StrokeIcon } from '../shell/NavIcon';
import { PageActions, PageSummary } from '../shell/PageActions';
import { ErrorLine, rawError } from '../../errors';
import { copyText } from '../../terminal/clipboard';
import { askNew } from '../../NewSession';
import { aliasFor, MachineMetaEditor, MachineRow, sshPlain, SshError, target, WorkerSummary, type Alias, type Access, type Channel, type Machine, type RowActs, type T } from './MachineRow';
import { PairMachine, type MachineSet } from './PairMachine';

export function MachinesPage({ core, t, toast, closeSettings, projects = [], reveal }: { core: CoreClient; t: T; toast?: (text: string) => void; closeSettings?: () => void; projects?: string[]; reveal?: (page: string, at: string) => void }) {
  const [rows, setRows] = useState<Machine[] | null>(null);
  const [local, setLocal] = useState<LocalMachineInfo | null>(null);
  const [localOpen, setLocalOpen] = useState(false);
  const notifyScope = () => window.dispatchEvent(new CustomEvent(MACHINES_CHANGED_EVENT));
  const [error, setError] = useState('');
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sharing, setSharing] = useState(false);
  // Ticket 336: the rows whose details are showing; each opens and closes on its own.
  const [expanded, setExpanded] = useState<string[]>([]);
  const toggle = (alias: string) => setExpanded((x) => x.includes(alias) ? x.filter((a) => a !== alias) : [...x, alias]);
  // Look 1117 v10 (C5): a machine edited while connected keeps that connection (its sessions stay) on the old values; its row says so until the connection is a new one.
  const connValues = useRef<Record<string, { since: number | undefined; host: string; user: string; port: string }>>({});
  const [oldValues, setOldValues] = useState<Record<string, number | undefined>>({});
  // A pairing whose access and folders the core refused: the machine is paired at the defaults; Retry sends the same request.
  const [setFailed, setSetFailed] = useState<Record<string, MachineSet>>({});
  const addButton = useRef<HTMLButtonElement>(null);
  // Ticket 1068: the card's alias offer opens the form on that alias; its Edit opens the form on the user field.
  const [prefill, setPrefill] = useState('');
  const [focusUser, setFocusUser] = useState(false);
  const [aliases, setAliases] = useState<Alias[]>([]);
  const offerFor = (m: Machine) => aliasFor(aliases, target(m));
  // Suggestions only help: a core without them still lets a host be typed. Read again when a form opens (a machine just added is no longer one).
  useEffect(() => { let live = true; void core.request({ op: 'machine_aliases' }).then((r) => live && setAliases((r as { aliases: Alias[] }).aliases), () => {}); return () => { live = false; }; }, [core, adding, editing]);
  const fail = (e: Error) => setError(rawError(e));
  const load = async (alias: string) => {
    const r = await core.request({ op: 'machine_details', alias }) as { machines: Machine[] };
    setRows((rows) => rows?.some((m) => m.machine === alias) ? rows.map((m) => (m.machine === alias ? r.machines[0] ?? m : m)) : [...(rows ?? []), ...r.machines]);
  };
  const alive = useRef(true);
  // `quiet`: the timed re-read; it never clears or sets the error line the user may be reading.
  const loadAll = (quiet = false) => {
    if (!quiet) setError('');
    void core.request({ op: 'machine_details' }).then((raw) => {
      if (!alive.current) return;
      const reply = raw as { local?: LocalMachineInfo; machines: Machine[] };
      setRows(reply.machines);
      if (reply.local) setLocal(reply.local);
    }, (e: Error) => alive.current && !quiet && fail(e));
  };
  useEffect(() => {
    alive.current = true;
    loadAll();
    return () => { alive.current = false; };
  }, [core]); // eslint-disable-line react-hooks/exhaustive-deps
  // Ticket 378: a machine's status changes on its own (a link drops, its core starts), so the list is read again every
  // 10 s while the page is open, the window is in front and nothing here is in progress.
  useEffect(() => {
    if (busy) return;
    const id = setInterval(() => document.visibilityState === 'visible' && loadAll(true), 10_000);
    return () => clearInterval(id);
  }, [core, busy]); // eslint-disable-line react-hooks/exhaustive-deps
  const status = async (alias: string, retry: boolean) => {
    setBusy(true); setError('');
    try {
      const r = await core.request({ op: 'machine_status', label: alias, retry }) as { machines: { machine: string; channel?: Channel; error?: string }[] };
      setRows((rows) => rows?.map((m) => m.machine === alias ? { ...m, channel: r.machines[0]?.channel ?? null, error: r.machines[0]?.error } : m) ?? null);
      notifyScope();
      return r.machines[0];
    } catch (e) { fail(e as Error); }
    finally { setBusy(false); }
  };
  const forget = async () => {
    setBusy(true); setError('');
    try {
      await core.request({ op: 'forget_machine', alias: removing });
      setRows((r) => r?.filter((m) => m.machine !== removing) ?? null);
      setExpanded((x) => x.filter((a) => a !== removing));
      setSetFailed(({ [removing!]: _, ...rest }) => rest);
      setRemoving(null);
      notifyScope();
    } catch (e) { fail(e as Error); }
    finally { setBusy(false); }
  };
  // `machine_set`: the row then shows what the core saved. A changed access applies from the machine's next start.
  const set = async (alias: string, patch: { access?: Access; projects?: Record<string, string> }) => {
    setBusy(true); setError('');
    try {
      await core.request({ op: 'machine_set', alias, ...patch });
      setSetFailed(({ [alias]: _, ...rest }) => rest);
      await load(alias);
      notifyScope();
      return true;
    } catch (e) { fail(e as Error); return false; }
    finally { setBusy(false); }
  };
  const setMetaTarget = async (
    target: { kind: 'this_mac' } | { kind: 'alias'; alias: string },
    patch: { role_note?: string | null; max_workers?: number | null },
  ) => {
    setBusy(true); setError('');
    try {
      await core.request({ op: 'machine_meta_set', target, ...patch });
      loadAll(true);
      notifyScope();
      return true;
    } catch (e) { fail(e as Error); return false; }
    finally { setBusy(false); }
  };
  const acts: RowActs = {
    status,
    // A local shell tab running ssh with the overrides the channel passes (discovery.rs `options`), each its own argument.
    terminal: async (m) => {
      setError('');
      const s = m.saved;
      const args = ['ssh', ...(s?.host && s.host !== m.machine ? ['-o', `HostName=${s.host}`] : []), ...(s?.user ? ['-o', `User=${s.user}`] : []), ...(s?.port ? ['-o', `Port=${s.port}`] : []), '--', m.machine];
      try { await core.request({ op: 'start', session: { kind: 'shell', project: '', label: `ssh ${m.machine}`, args, resume: null } }); toast?.(t('machines.terminalOpened', { alias: m.machine })); }
      catch (e) { fail(e as Error); }
    },
    edit: (alias, user) => { setAdding(false); setFocusUser(user); setEditing(alias); },
    offer: (name) => { setEditing(null); setPrefill(name); setAdding(true); },
    remove: setRemoving,
    // Ticket 980: a session on the machine: the folder is picked or typed in the row, the agent in the New session list that opens.
    start: (alias, folder) => { flushSync(() => closeSettings?.()); askNew(folder, undefined, alias); },
    set,
    setMeta: (alias, patch) => setMetaTarget({ kind: 'alias', alias }, patch),
  };
  const isEmpty = rows?.length === 0 && !adding;
  return <section className="machines-page" aria-labelledby="h-machines">
    {/* Ticket 250: the page header carries the title and the Pair button (final.html); the heading stays for the search. */}
    <h2 id="h-machines" className="sr" tabIndex={-1}>{t('page.machines')}</h2>
    <PageActions>{!isEmpty && <button ref={addButton} className="btn withicon" aria-expanded={adding} onClick={() => { setEditing(null); setPrefill(''); setFocusUser(false); setAdding(!adding); }}><Icon name="plus" size={14} />{t('machinesAccess.pair')}</button>}<button className="btn" aria-expanded={sharing} onClick={() => setSharing(!sharing)}>{t('machines.share')}</button></PageActions>
    {sharing && <ShareThisMac core={core} t={t} onClose={() => setSharing(false)} />}
    {error && sshPlain(t, error) ? <div role="alert" data-error="plain"><SshError t={t} text={error} /></div> : <ErrorLine t={t} error={error} className="" foreign retry={rows === null ? loadAll : undefined} />}
    {rows === null && <p role="status">{t('machines.loading')}</p>}
    {/* Ticket 1043: the count line is the page's summary under its title. */}
    <PageSummary parts={[[t('summary.machines'), rows?.length], [t('summary.connected'), !!rows?.length && rows.filter((m) => m.channel?.state === 'up').length], [t('summary.unreachable'), !!rows?.length && rows.filter((m) => m.channel?.state === 'down' || m.channel?.state === 'version_mismatch').length]]} />
    {rows && <div className="scard">
      {/* This Mac: its permission is per agent (Accounts & Models); role note & worker cap live in machine-meta.v1.json. */}
      <article className="machine-card" data-this-mac="">
        <div className="prv-row prv-hd machine-local">
          <StrokeIcon name="server" />
          <span className="prv-nm"><span className="prv-name">{t('machinesAccess.thisMac')}</span></span>
          <span className="prv-meta machine-line">{local?.role_note ? <><span className="machine-role">{local.role_note}</span>{' · '}</> : null}{t('machinesAccess.thisMacLine')}</span>
          <span className="prv-chips">
            <WorkerSummary t={t} active={local?.active_workers} cap={local?.max_workers} />
            <button type="button" className="machine-btn" aria-expanded={localOpen} onClick={() => setLocalOpen((v) => !v)}>{t('machines.roleAndCap')}</button>
            <button type="button" className="machine-btn" onClick={() => reveal?.('providers', '#h-accounts')}>{t('machinesAccess.thisMacOpen')}</button>
          </span>
        </div>
        {localOpen && (
          <div className="machine-detail machine-local-detail" id="machine-detail-this-mac">
            <MachineMetaEditor
              t={t}
              idPrefix="this-mac"
              roleNote={local?.role_note}
              maxWorkers={local?.max_workers}
              busy={busy}
              onSave={(patch) => setMetaTarget({ kind: 'this_mac' }, patch)}
            />
          </div>
        )}
      </article>
      {isEmpty && (
        <div className="sempty-card empty">
          <StrokeIcon name="server" />
          <p>{t('machines.empty')}</p>
          <button ref={addButton} type="button" className="btn withicon" aria-expanded={adding} onClick={() => { setEditing(null); setPrefill(''); setFocusUser(false); setAdding(true); }}><Icon name="plus" size={14} />{t('machinesAccess.pair')}</button>
        </div>
      )}
      {rows.map((m) => {
        const failed = setFailed[m.machine];
        return <MachineRow key={m.machine} m={m} t={t} busy={busy} isOpen={expanded.includes(m.machine)} toggle={() => toggle(m.machine)} old={m.channel?.state === 'up' && oldValues[m.machine] === m.channel?.since_ms} offer={offerFor(m)} projects={projects} setFailed={failed && { retry: () => void set(m.machine, { access: failed.access, projects: failed.projects }) }} acts={acts} />;
      })}
    </div>}
    {(adding || editing) && <PairMachine key={`${editing ?? ''}|${prefill}|${focusUser}`} core={core} t={t} aliases={aliases} projects={projects} prefill={prefill} focusUser={focusUser} edit={rows?.find((m) => m.machine === editing)} onAdded={async (alias, host, d, failed) => {
      if (!editing) { setAdding(false); toast?.(t('machines.added', { alias })); if (failed) setSetFailed((f) => ({ ...f, [alias]: failed })); await load(alias); await status(alias, false); notifyScope(); return; }
      // The channel reads the saved values when it next connects: a live one is left alone (its sessions stay), any other retries now.
      const channel = rows?.find((m) => m.machine === alias)?.channel;
      const up = channel?.state === 'up';
      // The values the live connection started with: kept at the first edit of that connection. Editing back to them is no longer "old values".
      if (up) {
        const was = rows?.find((m) => m.machine === alias)?.saved;
        if (connValues.current[alias]?.since !== channel.since_ms) connValues.current[alias] = { since: channel.since_ms, host: was?.host ?? alias, user: was?.user ?? '', port: String(was?.port ?? '') };
        const c0 = connValues.current[alias]!;
        const same = host === c0.host && (d.user ?? '') === c0.user && String(d.port ?? '') === c0.port;
        setOldValues((o) => ({ ...o, [alias]: same ? undefined : channel.since_ms }));
      }
      setEditing(null); toast?.(t(up ? 'machines.editSavedLater' : 'machines.editSaved', { alias: host && host !== alias ? `${alias} (${host})` : alias })); await load(alias); if (!up) await status(alias, true);
    }} onError={fail} onCancel={() => { flushSync(() => { setAdding(false); setEditing(null); }); addButton.current?.focus(); }} />}
    {removing && <RemoveConfirm alias={removing} t={t} busy={busy} onCancel={() => setRemoving(null)} onConfirm={() => void forget()} />}
  </section>;
}
function RemoveConfirm({ alias, t, busy, onCancel, onConfirm }: { alias: string; t: T; busy: boolean; onCancel: () => void; onConfirm: () => void }) {
  const cancel = useRef<HTMLButtonElement>(null);
  useEffect(() => cancel.current?.focus(), []);
  return <div className="machine-add" role="group" aria-label={t('machines.confirmTitle', { alias })} onKeyDown={(e) => { if (e.key === 'Escape' && !e.nativeEvent.isComposing) { e.preventDefault(); if (!busy) onCancel(); } }}>
    <p>{t('machines.confirm', { alias })}</p>
    <button className="machine-btn danger" disabled={busy} aria-busy={busy || undefined} onClick={onConfirm}>{t('machines.confirmRemove')}</button> <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} ref={cancel} onClick={onCancel}>{t('machines.cancel')}</button>
  </div>;
}
/** Ticket 1050: this Mac's link for Add machine on another Mac. It holds no secret; Remote Login off says how to turn it on. */
function ShareThisMac({ core, t, onClose }: { core: CoreClient; t: T; onClose: () => void }) {
  const [got, setGot] = useState<{ remote_login: boolean; shares: { host: string; link: string }[] } | null>(null);
  const [error, setError] = useState('');
  const [pick, setPick] = useState(0);
  const [copied, setCopied] = useState<'ok' | 'failed' | null>(null);
  useEffect(() => { let live = true; void core.request({ op: 'machine_share' }).then((r) => live && setGot(r as never), (e: Error) => live && setError(rawError(e))); return () => { live = false; }; }, [core]);
  useEffect(() => { if (!copied) return; const id = setTimeout(() => setCopied(null), 3000); return () => clearTimeout(id); }, [copied]);
  const link = got?.shares[pick]?.link;
  return <div className="machine-add" role="group" aria-label={t('machines.share')} onKeyDown={(e) => { if (e.key === 'Escape' && !e.nativeEvent.isComposing) { e.preventDefault(); onClose(); } }}>
    <b>{t('machines.share')}</b>
    {!got && !error && <p role="status">{t('machines.loading')}</p>}
    <ErrorLine t={t} error={error} className="" foreign />
    {got && !got.remote_login && <p role="alert">{t('machines.shareOff')}</p>}
    {got?.remote_login && !link && <p role="alert">{t('machines.shareNone')}</p>}
    {got && got.shares.length > 1 && <p><select className="sinp" aria-label={t('machines.shareHost')} value={pick} onChange={(e) => setPick(Number(e.target.value))}>{got.shares.map((s, i) => <option key={s.host} value={i}>{s.host}</option>)}</select></p>}
    {link && <p><code className="machine-mono">{link}</code> <button className="machine-btn" onClick={() => void copyText(link).then((ok) => setCopied(ok ? 'ok' : 'failed'))}>{copied === 'ok' ? t('machines.v25.copied') : t('machines.v25.copy')}</button>{copied === 'failed' && <span role="status" className="machine-copy-failed"> {t('machines.v25.copyFailed')}</span>}</p>}
    {link && <p>{t('machines.shareNote')}</p>}
    <button className="machine-btn" onClick={onClose}>{t('machines.shareClose')}</button>
  </div>;
}

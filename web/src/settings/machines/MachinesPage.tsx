import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react';
import { flushSync } from 'react-dom';
import type { CoreClient, LinkView } from '../../api';
import { MACHINES_CHANGED_EVENT } from '../shell/scope';
import '../accounts/accounts.css';
import './machines.css';
import { Icon } from '../../icons/Icon';
import { PageActions, PageSummary } from '../shell/PageActions';
import { ErrorLine, rawError } from '../../errors';
import { PLAIN } from '../../plainText';
import { copyText } from '../../terminal/clipboard';
import { askNew } from '../../NewSession';
import { fleetFrom, setFleet, type Fleet, type FleetMachine, type StatusReply } from '../../machines/fleet';
import { readPermissions } from '../agents/newDefaults';
import { aliasFor, MachineRow, sshPlain, SshError, target, type Alias, type Channel, type Machine, type RowActs, type T } from './MachineRow';
import { PairMachine, type MachineSet } from './PairMachine';
import { anyWritable, linksOutCount, FleetRow, MachineList, MachineMap, SoloCard, type Placement } from './Overview';
import { MachineDetail, type DetailActs, type PolicyPatch } from './MachineDetail';
import { LinkModal } from './LinkModal';
import { machineCall, policyCall, type PolicyOp } from '../../machines/wire';
import { once } from '../../once';

const metaTarget = (m: FleetMachine) => (m.local ? { kind: 'this_mac' as const } : { kind: 'alias' as const, alias: m.alias! });
export function MachinesPage({ core, t, toast, closeSettings, projects = [], reveal }: { core: CoreClient; t: T; toast?: (text: string) => void; closeSettings?: () => void; projects?: string[]; reveal?: (page: string, at: string) => void }) {
  const [rows, setRows] = useState<Machine[] | null>(null);
  const [fleet, setLocalFleet] = useState<Fleet | null>(null);
  const [links, setLinks] = useState<LinkView[]>([]);
  const notifyScope = () => window.dispatchEvent(new CustomEvent(MACHINES_CHANGED_EVENT));
  const [error, setError] = useState('');
  const [adding, setAdding] = useState(false);
  const [removing, setRemoving] = useState<string | null>(null);
  const [editing, setEditing] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [sharing, setSharing] = useState(false);
  // The one open machine: its detail panel shows inline below the machines (owner lock 2026-12-12), never as a drawer.
  const [open, setOpen] = useState<string | null>(null);
  const [view, setView] = useState<'map' | 'list' | null>(null);
  const [query, setQuery] = useState('');
  const [linking, setLinking] = useState<{ edit?: { machine: FleetMachine; link?: LinkView } } | null>(null);
  const [allowFull, setAllowFull] = useState(true);
  // A pairing whose access and folders the core refused: the machine is paired at the defaults; Retry sends the same request.
  const [setFailed, setSetFailed] = useState<Record<string, MachineSet>>({});
  // Look 1117 v10 (C5): a machine edited while connected keeps that connection (its sessions stay) on the old values; its row says so until the connection is a new one.
  const connValues = useRef<Record<string, { since: number | undefined; host: string; user: string; port: string }>>({});
  const [oldValues, setOldValues] = useState<Record<string, number | undefined>>({});
  const addButton = useRef<HTMLButtonElement>(null);
  // The control that opened the Link dialog (the Add button, an arrow, a chip or a row): focus goes back to it on close and on save.
  const opener = useRef<HTMLElement | null>(null);
  // Ticket 1068: the card's alias offer opens the form on that alias; its Edit opens the form on the user field.
  const [prefill, setPrefill] = useState('');
  const [focusUser, setFocusUser] = useState(false);
  const [aliases, setAliases] = useState<Alias[]>([]);
  const offerFor = (m: Machine) => aliasFor(aliases, target(m));
  // Suggestions only help: a core without them still lets a host be typed. Read again when a form opens (a machine just added is no longer one).
  useEffect(() => { let live = true; void core.request({ op: 'machine_aliases' }).then((r) => live && setAliases((r as { aliases: Alias[] }).aliases), () => {}); return () => { live = false; }; }, [core, adding, editing, linking]);
  // `Full access` in the Link modal follows the core's `Allow Full access` lock; an unreadable answer locks it.
  useEffect(() => { let live = true; void readPermissions<{ allow_full_access?: boolean }>(core).then((r) => live && setAllowFull(r.allow_full_access !== false), () => live && setAllowFull(false)); return () => { live = false; }; }, [core, linking]);
  const fail = (e: Error) => setError(rawError(e));
  const load = async (alias: string) => {
    const r = await core.request({ op: 'machine_details', alias }) as { machines: Machine[] };
    setRows((rows) => rows?.some((m) => m.machine === alias) ? rows.map((m) => (m.machine === alias ? r.machines[0] ?? m : m)) : [...(rows ?? []), ...r.machines]);
  };
  const alive = useRef(true);
  const readFleet = () => Promise.all([
    machineCall(core, 'machine_status').then((r) => { if (!alive.current) return; const f = fleetFrom(r as StatusReply, t('machinesAccess.thisMac')); setLocalFleet(f); setFleet(f); }),
    machineCall(core, 'links').then((r) => alive.current && setLinks((r as { links?: LinkView[] }).links ?? []), () => {}),
  ]);
  // `quiet`: the timed re-read; it never clears or sets the error line the user may be reading.
  const loadAll = (quiet = false) => {
    if (!quiet) setError('');
    const details = core.request({ op: 'machine_details' }).then((raw) => {
      if (!alive.current) return;
      setRows((raw as { machines: Machine[] }).machines);
      void machineCall(core, 'links').then((r) => alive.current && setLinks((r as { links?: LinkView[] }).links ?? []), () => {});
    }, (e: Error) => alive.current && !quiet && fail(e));
    const fleetRead = readFleet().catch((e: Error) => alive.current && !quiet && fail(e));
    return Promise.all([details, fleetRead]);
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
      if (open === removing) setOpen(null);
      setSetFailed(({ [removing!]: _, ...rest }) => rest);
      setRemoving(null);
      void readFleet();
      notifyScope();
    } catch (e) { fail(e as Error); }
    finally { setBusy(false); }
  };
  /** One `machine_policy` write, then the snapshot is read again so the page shows what the core saved. */
  const policy = async (op: PolicyOp, body: Record<string, unknown>) => {
    setBusy(true); setError('');
    try {
      await policyCall(core, op, body);
      await readFleet();
      notifyScope();
      return true;
    } catch (e) { fail(e as Error); return false; }
    finally { setBusy(false); }
  };
  const retrySet = async (alias: string, f: MachineSet) => {
    setBusy(true); setError('');
    try {
      await core.request({ op: 'machine_set', alias, access: f.access, projects: f.projects });
      setSetFailed(({ [alias]: _, ...rest }) => rest);
      await load(alias);
      void readFleet().catch(() => {}); // the map's access word comes from the fleet read
      notifyScope();
    } catch (e) { fail(e as Error); }
    finally { setBusy(false); }
  };
  const rename = async (m: FleetMachine, displayName: string | null) => {
    setBusy(true);
    try {
      await policyCall(core, 'set', { target: metaTarget(m), display_name: displayName });
      await readFleet();
      notifyScope();
      return { ok: true };
    } catch (e) {
      return { ok: false, error: rawError(e) };
    } finally {
      setBusy(false);
    }
  };
  const detailActs: DetailActs = {
    set: (m, patch: PolicyPatch) => policy('set', { target: metaTarget(m), ...patch }),
    rename,
    when: (m, action) => policy('when', { target: metaTarget(m), action }),
    editLink: (m, link, from) => openLink({ edit: { machine: m, link } }, from),
    openProjects: () => reveal?.('projects', '#h-projects'),
    startLocal: () => { flushSync(() => closeSettings?.()); askNew(); },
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
  };
  const list = fleet?.machines ?? [];
  const peers = list.filter((m) => !m.local);
  const n = list.length;
  const big = n > 8;
  const shownView = view ?? (big ? 'list' : 'map');
  const opened = list.find((m) => m.id === open) ?? null;
  const row = opened && !opened.local ? rows?.find((r) => r.machine === opened.alias) : undefined;
  const toggleOpen = (id: string) => setOpen((o) => (o === id ? null : id));
  // `from` is the clicked control: WebKit does not focus a button on click, so activeElement may be an older control (the search box).
  const openLink = (next: NonNullable<typeof linking>, from?: HTMLElement) => { opener.current = from ?? (document.activeElement as HTMLElement | null); setLinking(next); };
  // A click may leave focus on the body (WebKit does not focus a button on click) or the opener may be gone: then the Add button.
  const closeLink = () => {
    const back = opener.current;
    opener.current = null;
    setLinking(null);
    (back && back !== document.body && back.isConnected ? back : addButton.current)?.focus();
  };
  const linkNew = () => { setEditing(null); setAdding(false); openLink({}); };
  // Esc closes the open detail panel from the machine or from inside the panel, and gives focus back to the machine
  // (the old row did the same); a dialog or a field that used Esc first has already prevented it.
  const escClose = (e: ReactKeyboardEvent) => {
    if (e.key !== 'Escape' || !open || e.defaultPrevented || e.nativeEvent.isComposing) return;
    if (!(e.target as HTMLElement).closest('[data-machine-detail], [data-machine-node], [data-machine-item]')) return;
    e.preventDefault();
    const id = open;
    setOpen(null);
    document.querySelector<HTMLElement>(`[data-machine-node="${CSS.escape(id)}"], [data-machine-item="${CSS.escape(id)}"]`)?.focus();
  };
  return <section className="machines-page" aria-labelledby="h-machines" onKeyDown={escClose}>
    {/* Ticket 250: the page header carries the title and the Link button (final.html); the heading stays for the search. */}
    <h2 id="h-machines" className="sr" tabIndex={-1}>{t('page.machines')}</h2>
    <PageActions><button ref={addButton} className="btn withicon" onClick={linkNew}><Icon name="plus" size={14} />{t('machineUi.linkMachine')}</button><button className="btn" aria-expanded={sharing} onClick={() => setSharing(!sharing)}>{t('machines.share')}</button></PageActions>
    {sharing && <ShareThisMac core={core} t={t} onClose={() => setSharing(false)} />}
    {error && sshPlain(t, error) ? <div role="alert" data-error="plain"><SshError t={t} text={error} /></div> : <ErrorLine t={t} error={error} className="" foreign retry={fleet === null ? loadAll : undefined} />}
    {fleet === null && <p role="status">{t('machines.loading')}</p>}
    {/* The header count includes This Mac; the link and offline counts only once another machine is linked. */}
    {fleet && <PageSummary parts={[[t('summary.machines'), n], [t('machineUi.sumLinks'), n > 1 && linksOutCount(links, peers.length)], [t('machineUi.sumOffline'), n > 1 && peers.filter((m) => !m.online).length]]} />}
    {fleet && n === 1 && <SoloCard t={t} m={list[0]!} open={open === list[0]!.id} onOpen={() => toggleOpen(list[0]!.id)} />}
    {fleet && n > 1 && <>
      {anyWritable(list) && <FleetRow t={t} value={fleet.runsOn} localName={list.find((m) => m.local)?.name} busy={busy} onChange={(v) => void policy('set', { target: { kind: 'this_mac' }, fleet_runs_on: v })} />}
      <div className="mach-sh">
        <h3>{t('page.machines')}</h3>
        <div className="mach-sh-tools">
          <input
            {...PLAIN}
            className="sinp mach-find"
            type="search"
            aria-label={t('machineUi.search')}
            placeholder={t('machineUi.search')}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
          <div className="mach-view" role="group" aria-label={t('machineUi.view')}>
            {(['map', 'list'] as const).map((v) => <button key={v} type="button" aria-pressed={shownView === v} onClick={() => setView(v)}>{t(v === 'map' ? 'machineUi.map' : 'machineUi.list')}</button>)}
          </div>
        </div>
      </div>
      {shownView === 'map'
        ? <MachineMap
            t={t}
            list={list}
            links={links}
            hosts={Object.fromEntries((rows ?? []).map((r) => [r.machine, r.host]))}
            transports={Object.fromEntries((rows ?? []).map((r) => [r.machine, r.transport]))}
            query={query}
            open={open}
            onOpen={toggleOpen}
            onEdit={(m, from) => openLink({ edit: { machine: m, link: links.find((l) => l.alias === m.alias && l.editable !== false) } }, from)}
            onQuickLink={linkNew}
          />
        : <MachineList t={t} list={list} big={big} query={query} open={open} onOpen={toggleOpen} onPlace={(m, p: Placement) => void detailActs.set(m, { placement: p })} />}
    </>}
    {/* A pair whose access or folders were not saved opens Connection, where its Retry is: it must not go unseen. */}
    {opened && <MachineDetail key={opened.id} t={t} m={opened} list={list} links={links} busy={busy} acts={detailActs} projects={projects} row={row} rowActs={acts} connectionOpen={!!(opened.alias && setFailed[opened.alias])}
      renderConnection={(hideError) => row && <MachineRow m={row} t={t} busy={busy} isOpen toggle={() => {}} bare hideError={hideError} old={row.channel?.state === 'up' && oldValues[row.machine] === row.channel?.since_ms} offer={offerFor(row)} setFailed={setFailed[row.machine] && { retry: () => void retrySet(row.machine, setFailed[row.machine]!) }} acts={acts} />} />}
    {linking && <LinkModal core={core} t={t} list={list} aliases={aliases} projects={projects} allowFull={allowFull} edit={linking.edit}
      onClose={closeLink}
      onOther={() => { setLinking(null); setPrefill(''); setFocusUser(false); setAdding(true); }}
      openApprovals={() => { setLinking(null); reveal?.('approvals', '#h-approvals'); }}
      onDone={(text) => {
        closeLink();
        toast?.(text);
        // An unlink removes the chip or row that held focus when the re-read lands: focus would drop to the body, so it goes to Add.
        void loadAll(true).then(() => { if (alive.current && (!document.activeElement || document.activeElement === document.body)) addButton.current?.focus(); });
        notifyScope();
      }} />}
    {(adding || editing) && <PairMachine key={`${editing ?? ''}|${prefill}|${focusUser}`} core={core} t={t} aliases={aliases} projects={projects} prefill={prefill} focusUser={focusUser} edit={rows?.find((m) => m.machine === editing)} onAdded={async (alias, host, d, failed) => {
      if (!editing) { setAdding(false); toast?.(t('machines.added', { alias })); if (failed) setSetFailed((f) => ({ ...f, [alias]: failed })); await load(alias); await status(alias, false); void readFleet(); setOpen(alias); notifyScope(); return; }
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
    <button className="machine-btn danger" disabled={busy} aria-busy={busy || undefined} onClick={once(onConfirm)}>{t('machines.confirmRemove')}</button> <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} ref={cancel} onClick={onCancel}>{t('machines.cancel')}</button>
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

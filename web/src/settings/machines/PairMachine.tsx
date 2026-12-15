// Phase 3 PR 3: Pair a machine (moved from MachinesPage.tsx's AddMachine; its fields and their logic are unchanged).
import { PLAIN } from '../../plainText';
import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import type { CoreClient } from '../../api';
import { Why, RadioCards } from '../shell/Row';
import { rawError } from '../../errors';
import { ACCESS, aliasFor, aliasText, FixCommand, SshError, type Access, type Alias, type Machine, type T } from './MachineRow';
import { FolderRows, folderMap, plainPath, type Pairs } from './MachineFolders';
type SetReq = { op: 'machine_set'; alias: string; access: Access; projects: Record<string, string> };
export type { SetReq as MachineSet };
type Probe = { ok: boolean; text: string };
/** v25f (owner F8, decision A): one Host field that suggests aliases, optional user and port, Test; Add never needs Test. */
/** Edit (`edit`): the same form filled with what was saved; it saves over that alias, and unchanged values send nothing. */
/** Phase 3 PR 3: a new machine is paired in 4 steps (Address, Verify, Access, Project folders) with Back, Cancel and
 *  Continue; Enter continues, Esc cancels, and every typed value stays across the steps. An edit is today's one form. */
export function PairMachine({ core, t, aliases, projects, prefill = '', focusUser = false, edit, onAdded, onError, onCancel }: { core: CoreClient; t: T; aliases: Alias[]; projects: string[]; prefill?: string; focusUser?: boolean; edit?: Machine; onAdded: (alias: string, host: string, d: { user?: string; port?: number }, failed?: SetReq) => Promise<void>; onError: (e: Error) => void; onCancel: () => void }) {
  const [step, setStep] = useState(1);
  const [access, setAccess] = useState<Access>('approval-required');
  const [folders, setFolders] = useState<Pairs>([]);
  const [foldersBad, setFoldersBad] = useState(false);
  const steps = !edit;
  const was = { host: edit ? edit.saved?.host ?? edit.machine : prefill, user: edit?.saved?.user ?? '', port: String(edit?.saved?.port ?? '') };
  const [host, setHost] = useState(was.host);
  const [user, setUser] = useState(was.user);
  const [port, setPort] = useState(was.port);
  const [more, setMore] = useState(!!(was.user || was.port) || focusUser);
  const [listOpen, setListOpen] = useState(false);
  const [pick, setPick] = useState(-1);
  const [probe, setProbe] = useState<Probe | null>(null);
  const [testing, setTesting] = useState(false);
  const [busy, setBusy] = useState(false);
  // Ticket 1050: a pasted share link; any edit of host, user or port drops it (its fingerprint names that host only).
  const [pasting, setPasting] = useState(false);
  const [linkText, setLinkText] = useState('');
  const [linked, setLinked] = useState<Linked | null>(null);
  const [mismatch, setMismatch] = useState<string | null>(null);
  const [copyId, setCopyId] = useState(false);
  const unlink = () => { setLinked(null); setMismatch(null); setCopyId(false); };
  const paste = (text: string) => {
    setLinkText(text); setProbe(null); unlink();
    const l = parseLink(text);
    if (!l) return;
    setLinked(l); setHost(l.host); setUser(l.user); setPort(String(l.port)); setMore(true);
  };
  const input = useRef<HTMLInputElement>(null);
  const userInput = useRef<HTMLInputElement>(null);
  const blurTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const cancelBlur = () => { if (blurTimer.current) { clearTimeout(blurTimer.current); blurTimer.current = null; } };
  useEffect(() => () => cancelBlur(), []);
  useEffect(() => (focusUser ? userInput : input).current?.focus(), []); // eslint-disable-line react-hooks/exhaustive-deps
  const needle = host.trim().toLowerCase();
  const shown = aliases
    .filter((a) => (a.source === 'tailscale' ? `${a.name} ${a.host ?? ''} ${a.tailscale_ip ?? ''}` : a.name).toLowerCase().includes(needle))
    .slice(0, 8);
  const expanded = listOpen && shown.length > 0 && !(shown.length === 1 && (shown[0]!.name === host || shown[0]!.host === host));
  const offer = !edit && !user.trim() ? aliasFor(aliases, host) : undefined;
  const choose = (a: Alias) => { cancelBlur(); setHost(a.source === 'tailscale' ? (a.host || a.name) : a.name); setListOpen(false); setPick(-1); setProbe(null); unlink(); };
  const details = () => ({ host: host.trim(), user: user.trim() || undefined, port: port.trim() ? Number(port) : undefined });
  const test = async () => {
    setTesting(true); setProbe(null); setMismatch(null); setCopyId(false);
    if (linked) {
      try {
        const r = await core.request({ op: 'machine_trust', alias: linked.label || linked.host, link: linked.text }) as { live: string; trusted: boolean; error?: string | null };
        if (!r.trusted) setMismatch(r.live);
        else if (r.error) { setProbe({ ok: false, text: r.error }); setCopyId(/Permission denied \(publickey/i.test(r.error)); }
        else setProbe({ ok: true, text: t('machines.linkTrusted') });
      } catch (e) { setProbe({ ok: false, text: rawError(e) }); }
      finally { setTesting(false); }
      return;
    }
    try { const r = await core.request({ op: 'machine_probe', ...details() }) as { error?: string | null }; setProbe(r.error ? { ok: false, text: r.error } : { ok: true, text: t('machines.reachable') }); }
    catch (e) { setProbe({ ok: false, text: rawError(e) }); }
    finally { setTesting(false); }
  };
  const valid = /^[a-zA-Z0-9_.][a-zA-Z0-9_.-]{0,127}$/.test(host.trim()) && /^\d{0,5}$/.test(port.trim());
  // Ticket 543: an empty host only waits for typing (data-idle); a host or port the core would refuse says so on its own line.
  const refused = !valid && (host.trim() !== '' || port.trim() !== '');
  const add = async () => {
    const d = details();
    if (edit && d.host === was.host && (d.user ?? '') === was.user && String(d.port ?? '') === was.port) return onCancel();
    if (steps && !folders.every(([, r]) => plainPath(r.trim()))) return setFoldersBad(true);
    setBusy(true);
    const alias = edit?.machine ?? (linked?.label || d.host);
    try { await core.request({ op: 'add_machine', alias, ...d, ...(edit ? { replace: true } : {}) }); }
    catch (e) { onError(e as Error); setBusy(false); return; }
    // The machine is paired now. Its access and folders go after; a refusal leaves it at Approval required with no folders,
    // and the row's Retry (or its own controls) is the next pass. The default with no folders is what the core already has.
    const set: SetReq = { op: 'machine_set', alias, access, projects: folderMap(folders) };
    let failed: SetReq | undefined;
    if (steps && (access !== 'approval-required' || folders.length)) await core.request(set).catch(() => (failed = set));
    try { await onAdded(alias, d.host, d, failed); }
    finally { setBusy(false); }
  };
  // Continue: the address must be one the core takes; a link whose host key did not match stops at Verify.
  const can = step === 1 ? valid : step === 2 ? !(mismatch && linked) && !testing : true;
  const next = () => (step < 4 ? can && setStep(step + 1) : void add());
  const stepRef = useRef<HTMLDivElement>(null);
  // Each new step takes focus on its first control; the first render keeps the Host field's (or the User field's).
  const moved = useRef(false);
  useEffect(() => {
    if (moved.current) stepRef.current?.querySelector<HTMLElement>('input:checked, input:not([type=radio]), select, button.btn')?.focus();
    moved.current = true;
  }, [step]);
  const onHostKey = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault(); setListOpen(true);
      const n = shown.length;
      if (n) setPick((p) => e.key === 'ArrowDown' ? (p + 1) % n : p <= 0 ? n - 1 : p - 1);
    } else if (e.key === 'Enter' && expanded && pick >= 0) { e.preventDefault(); choose(shown[pick]!); }
    else if (e.key === 'Escape' && expanded) { e.stopPropagation(); setListOpen(false); }
  };
  const address = <>
    <div className="machine-combo">
      <input {...PLAIN} id="machine-alias" ref={input} role="combobox" aria-label={t('machines.host')} aria-autocomplete="list" aria-expanded={expanded} aria-controls="machine-aliases" aria-activedescendant={expanded && pick >= 0 ? `machine-alias-${pick}` : undefined}
        value={host} onChange={(e) => { setHost(e.target.value); setListOpen(true); setPick(-1); setProbe(null); unlink(); }} onFocus={() => { cancelBlur(); setListOpen(true); }} onBlur={() => { cancelBlur(); blurTimer.current = setTimeout(() => setListOpen(false), 150); }} onKeyDown={onHostKey} autoComplete="off" spellCheck={false} />
      {expanded && (
        <ul id="machine-aliases" role="listbox" aria-label={t('machines.suggestions')}>
          {shown.map((a, i) => (
            <li key={a.name} id={`machine-alias-${i}`} role="option" aria-selected={i === pick} onMouseDown={(e) => { e.preventDefault(); choose(a); }}>
              {a.source === 'tailscale' ? <>{a.name} <span className="mach-chip mut">{t('machineUi.tailscale')}</span></> : a.name}
            </li>
          ))}
        </ul>
      )}
    </div>
    {expanded && <p className="machine-hint">{t('machines.pickHint')}</p>}
    {offer && <p className="machine-hint"><button type="button" className="machine-btn link" onClick={() => choose(offer)}>{aliasText(t, offer)}</button></p>}
    <p className="machine-hint">{t('machines.hostHelp')}</p>
    {refused && <p className="machine-hint"><Why id="why-machine-host" reason={t('settingsWhy.machineHost')} /></p>}
    {!edit && <div><button type="button" className="machine-btn link" aria-expanded={pasting} onClick={() => setPasting(!pasting)}>{t('machines.paste')}</button></div>}
    {pasting && <div><input {...PLAIN} className="sinp mono" aria-label={t('machines.link')} placeholder="nunchiro-machine:v1?…" value={linkText} onChange={(e) => paste(e.target.value)} autoComplete="off" spellCheck={false} /></div>}
    {pasting && linkText.trim() !== '' && !parseLink(linkText) && <p role="alert" className="machine-probe bad">{t('machines.linkBad')}</p>}
    {linked && <p className="machine-hint">{t('machines.linkKey')} <span className="machine-mono">{linked.hostkey}</span></p>}
    <div><button type="button" className="machine-btn link" aria-expanded={more} onClick={() => setMore(!more)}><span aria-hidden="true">{more ? '▾' : '▸'} </span>{t('machines.more')}</button></div>
    {more && <div><input {...PLAIN} ref={userInput} className="machine-small" aria-label={t('machines.user')} placeholder={t('machines.user')} value={user} onChange={(e) => { setUser(e.target.value); setProbe(null); unlink(); }} autoComplete="off" spellCheck={false} /><input {...PLAIN} className="machine-small" aria-label={t('machines.port')} placeholder={t('machines.port')} inputMode="numeric" value={port} onChange={(e) => { setPort(e.target.value); setProbe(null); unlink(); }} autoComplete="off" /></div>}
  </>;
  const testButton = <button type="button" className="btn" disabled={busy || testing || !valid} aria-busy={busy || testing || undefined} aria-describedby={refused ? 'why-machine-host' : undefined} data-idle={(!busy && !testing && !valid && !refused) || undefined} onClick={() => void test()}>{testing ? t('machines.testing') : t('machines.test')}</button>;
  const result = <>{probe && <span role="status" className={`machine-probe ${probe.ok ? 'ok' : 'bad'}`}><span aria-hidden="true">{probe.ok ? '✓ ' : '⚠ '}</span>{probe.ok ? probe.text : <SshError t={t} text={probe.text} />}</span>}</>;
  const verify = <>
    {mismatch && linked && <p role="alert" className="machine-probe bad">{t('machines.linkMismatch', { host: linked.host, want: linked.hostkey, live: mismatch })}</p>}
    {copyId && linked && <FixCommand t={t} text={t('machines.copyId')} command={`ssh-copy-id -p ${linked.port} ${linked.user}@${linked.host}`} />}
  </>;
  const cancel = <button type="button" className="btn" disabled={busy} aria-busy={busy || undefined} onClick={onCancel}>{t('machines.cancel')}</button>;
  const NAMES = ['address', 'verify', 'access', 'folders'] as const;
  return <form className="machine-add" onKeyDown={(e) => { if (e.key === 'Escape' && !e.nativeEvent.isComposing) { e.preventDefault(); if (!busy) onCancel(); } }} onSubmit={(e) => { e.preventDefault(); if (busy || testing) return; if (!steps) { if (valid) void add(); } else next(); }}>
    {!steps ? <>
      <label htmlFor="machine-alias"><b>{t('machines.editTitle', { alias: edit!.machine })}</b> {t('machines.hostNote')}</label>
      {address}
      <div>{testButton}<button className="btn p" disabled={busy || testing || !valid} aria-busy={busy || testing || undefined} aria-describedby={refused ? 'why-machine-host' : undefined} data-idle={(!busy && !testing && !valid && !refused) || undefined}>{t('machines.editSave')}</button> {cancel}
        {result}</div>
      {verify}
      <p>{t('machines.addNote')}</p>
    </> : <>
      <b>{t('machinesAccess.pair')}</b>
      <ol className="machine-steps" aria-label={t('machinesAccess.steps', { n: step })}>{NAMES.map((n, i) => <li key={n} aria-current={step === i + 1 ? 'step' : undefined}>{t('machinesAccess.step', { n: i + 1, name: t(`machinesAccess.step.${n}`) })}</li>)}</ol>
      <div ref={stepRef} className="machine-step">
        {step === 1 && <><label htmlFor="machine-alias" className="machine-hint">{t('machines.hostNote')}</label>{address}</>}
        {step === 2 && <><p className="machine-mono">{`ssh ${linked?.label || host.trim()}`}</p><div>{testButton} {result}</div>{verify}<p className="machine-hint">{t('machinesAccess.verifyNote')}</p></>}
        {step === 3 && <><RadioCards name="pair-access" value={access} onChange={setAccess} options={ACCESS.map((a): [Access, string, string] => [a, a === 'approval-required' ? `${t(`machinesAccess.level.${a}`)} · ${t('machinesAccess.recommended')}` : t(`machinesAccess.level.${a}`), t(`machinesAccess.levelDesc.${a}`)])} /><p className="machine-hint">{t('machinesAccess.accessNote')}</p></>}
        {step === 4 && <><FolderRows t={t} alias={linked?.label || host.trim()} projects={projects} rows={folders} onChange={(r) => (setFolders(r), setFoldersBad(false))} />{foldersBad && <p role="alert" className="machine-probe bad">{t('machinesAccess.foldersBad', { alias: linked?.label || host.trim() })}</p>}<p>{t('machines.addNote')}</p></>}
      </div>
      <div>{step > 1 && <button type="button" className="btn" disabled={busy} onClick={() => setStep(step - 1)}>{t('machinesAccess.back')}</button>} {cancel} <button className="btn p" disabled={busy || (step < 4 && !can)} aria-busy={busy || undefined} aria-describedby={step === 1 && refused ? 'why-machine-host' : undefined} data-idle={(step === 1 && !busy && !valid && !refused) || undefined}>{t(step < 4 ? 'machinesAccess.continue' : 'machinesAccess.pairGo')}</button></div>
    </>}
  </form>;
}

// Ticket 1050: the share link (docs/remote.md). The core parses it again on Test; this copy only fills the form.
type Linked = { host: string; user: string; port: number; hostkey: string; label?: string; text: string };
const LINK_FIELDS = ['host', 'user', 'port', 'hostkey', 'label'];
export function parseLink(raw: string): Linked | null {
  const text = raw.trim();
  if (text.length > 1024 || !text.startsWith('nunchiro-machine:v1?')) return null;
  const f: Record<string, string> = {};
  for (const pair of text.slice('nunchiro-machine:v1?'.length).split('&')) {
    const at = pair.indexOf('=');
    const key = pair.slice(0, at);
    if (at < 0 || !LINK_FIELDS.includes(key) || key in f) return null;
    f[key] = pair.slice(at + 1);
  }
  const { host = '', user = '', port = '', hostkey = '', label } = f;
  const ok = /^(?!-)[A-Za-z0-9.-]{1,253}$/.test(host) && /^(?!-)[A-Za-z0-9._-]{1,64}$/.test(user) && /^\d{1,5}$/.test(port) && Number(port) >= 1 && Number(port) <= 65535
    && /^SHA256:[A-Za-z0-9+/]{43}$/.test(hostkey) && (label === undefined || /^(?!-)[A-Za-z0-9_.-]{1,128}$/.test(label));
  return ok ? { host, user, port: Number(port), hostkey, label, text } : null;
}

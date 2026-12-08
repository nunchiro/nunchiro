// Phase 3 PR 3: one machine's row and its open body (split from MachinesPage.tsx; the helpers below moved unchanged).
import { PLAIN } from '../../plainText';
import { useEffect, useState } from 'react';
import type { Key } from '../../i18n';
import { Chip } from '../accounts/providers';
import { Icon } from '../../icons/Icon';
import { StrokeIcon } from '../shell/NavIcon';
import { Seg, Switch } from '../shell/Row';
import { useFeatureSetting } from '../useFeatureSetting';
import { ALERT_MACHINES, alertsOn } from '../../features/small-rows-values';
import { ErrorDetails } from '../../errors';
import { copyText } from '../../terminal/clipboard';
import { MachineFolders, plainPath } from './MachineFolders';
export type T = (key: Key, args?: Record<string, string | number>) => string;
export type Channel = { state: string; since_ms: number; remote_version?: string; remote_protocol?: number; local_protocol: number; error?: string; latency_ms?: number };
// Only a live connection has current remote facts; after a drop the version is what was last seen.
export const remoteText = (c: Channel | null, t: T, unknown: string) => c?.remote_version ? c.state === 'up' ? t('machines.v25.remoteValue', { version: c.remote_version, protocol: c.remote_protocol ?? unknown }) : t('machines.v25.lastSeen', { version: c.remote_version }) : unknown;
export const TONE: Record<string, 'ok' | 'warn' | 'bad' | 'run'> = { up: 'ok', connecting: 'run', reconnecting: 'warn', down: 'bad', version_mismatch: 'bad' };
// `saved`: what settings.json holds, without what `ssh -G` adds; the Edit form and Open terminal start from it.
// Ticket 1068: `host` and `user` are what the alias's Host block in ~/.ssh/config names.
export type Alias = { name: string; host?: string; user?: string };
export const aliasFor = (aliases: Alias[], host: string) => aliases.find((a) => a.host && a.host.toLowerCase() === host.trim().toLowerCase() && a.name !== host.trim());
export const aliasText = (t: T, a: Alias) => a.user ? t('machines.useAliasUser', { alias: a.name, user: a.user }) : t('machines.useAlias', { alias: a.name });
export type Machine = { access?: Access; projects?: Record<string, string>; machine: string; host: string | null; user: string | null; port: number | null; keys: string[]; fingerprint: string | null; channel: Channel | null; error?: string; saved?: { host: string | null; user: string | null; port: number | null }; role_note?: string | null; max_workers?: number | null; active_workers?: number };
// docs/remote.md: the one install and update command; Nunchiro never runs it on the remote.
const INSTALL = 'cargo install --locked --path crates/nunchiro --root "$HOME/.local"';
// The remote login shell ran, and `nunchiro` was not on its PATH (zsh, bash and sh wordings; 127 is the shell's own code for it).
// Ticket 991 C6: the common ssh failures (ssh's own words) as one plain sentence with what to do; the raw text stays
// under Details. Host key first: its message also says "Permission denied" further down.
export const KEY_DENIED = /Permission denied \(publickey/i;
const SSH: [RegExp, Key][] = [
  [/REMOTE HOST IDENTIFICATION HAS CHANGED|Host key verification failed/i, 'machines.ssh.hostKey'],
  [KEY_DENIED, 'machines.ssh.key'],
  [/Could not resolve hostname|nodename nor servname|Name or service not known/i, 'machines.ssh.dns'],
  [/Connection refused/i, 'machines.ssh.refused'],
  [/timed out/i, 'machines.ssh.timeout'],
];
export const sshPlain = (t: T, raw: string) => {
  const key = SSH.find(([re]) => re.test(raw))?.[1];
  return key && t(key);
};
export function SshError({ t, text }: { t: T; text: string }) {
  const plain = sshPlain(t, text);
  return plain ? <>{plain}<ErrorDetails t={t} details={text} /></> : <>{text}</>;
}
// Ticket 991 C5: the host an alias reaches, as saved here (an Edit changes it, the alias stays the machine's name).
export const target = (m: Machine) => m.saved?.host || m.machine;
export const notFound = (error?: string) => !!error && /exit status: 127\b|not found: nunchiro|nunchiro: (command )?not found/.test(error);

/** Each machine's access ceiling, in T3 Code's words; a row from an older core has none and reads as the default. */
export const ACCESS = ['approval-required', 'auto-accept-edits', 'auto', 'full-access'] as const;
export type Access = (typeof ACCESS)[number];
// Fail closed, as the core reads a broken value: anything that is not a known level is Approval required.
export const accessOf = (m: { access?: string }): Access => (ACCESS.includes(m.access as Access) ? (m.access as Access) : 'approval-required');
export function AccessPill({ t, access }: { t: T; access: Access }) {
  return <span className="machine-access" data-access={access}><StrokeIcon name={access === 'full-access' ? 'alert' : 'shield'} size={12} />{t(`machinesAccess.level.${access}`)}</span>;
}
/** What the row asks the page to do; the page holds the list, the busy flag and the shared error line. */
export type RowActs = {
  status: (alias: string, retry: boolean) => Promise<{ channel?: Channel } | undefined>;
  terminal: (m: Machine) => void;
  edit: (alias: string, focusUser: boolean) => void;
  offer: (name: string) => void;
  remove: (alias: string) => void;
  start: (alias: string, folder: string) => void;
  /** `machine_set`; false when the core refused it (the page's error line says why). */
  set: (alias: string, patch: { access?: Access; projects?: Record<string, string> }) => Promise<boolean>;
  /** `machine_meta_set` for a paired alias; editable even while the machine is offline. */
  setMeta: (alias: string, patch: { role_note?: string | null; max_workers?: number | null }) => Promise<boolean>;
};

export function WorkerSummary({ t, active = 0, cap }: { t: T; active?: number; cap?: number | null }) {
  if (!cap && active === 0) return null;
  return (
    <span className="machine-workers" data-machine-workers="">
      {cap ? t('machines.workersCap', { running: active, cap }) : t('machines.workersActive', { running: active })}
    </span>
  );
}

/** Role note (<=80 chars) and max concurrent workers (1..64 or blank for unlimited) editor, shared by This Mac and paired rows. */
export function MachineMetaEditor({
  t,
  idPrefix,
  roleNote,
  maxWorkers,
  busy,
  onSave,
}: {
  t: T;
  idPrefix: string;
  roleNote?: string | null;
  maxWorkers?: number | null;
  busy: boolean;
  onSave: (patch: { role_note?: string | null; max_workers?: number | null }) => Promise<boolean>;
}) {
  const [roleDraft, setRoleDraft] = useState<string | null>(null);
  const [roleErr, setRoleErr] = useState('');
  const [capDraft, setCapDraft] = useState<string | null>(null);
  const [capErr, setCapErr] = useState('');

  const curRole = roleNote ?? '';
  const curCap = maxWorkers != null ? String(maxWorkers) : '';

  const commitRole = () => {
    if (roleDraft === null) return;
    const trimmed = roleDraft.trim();
    if ([...trimmed].length > 80) {
      setRoleErr(t('machines.roleNoteTooLong'));
      return;
    }
    setRoleErr('');
    setRoleDraft(null);
    if (trimmed === curRole) return;
    void onSave({ role_note: trimmed ? trimmed : null });
  };

  const commitCap = () => {
    if (capDraft === null) return;
    const trimmed = capDraft.trim();
    if (!trimmed) {
      setCapErr('');
      setCapDraft(null);
      if (maxWorkers != null) void onSave({ max_workers: null });
      return;
    }
    const n = Number(trimmed);
    if (!Number.isInteger(n) || n < 1 || n > 64) {
      setCapErr(t('machines.maxWorkersInvalid'));
      return;
    }
    setCapErr('');
    setCapDraft(null);
    if (n !== maxWorkers) void onSave({ max_workers: n });
  };

  return (
    <div className="machine-meta-edit" data-machine-meta={idPrefix}>
      <label className="machine-meta-field">
        <span className="machine-meta-label">{t('machines.roleNote')}</span>
        <input
          {...PLAIN}
          className="sinp"
          data-role-note={idPrefix}
          aria-label={t('machines.roleNote')}
          aria-invalid={!!roleErr}
          placeholder={t('machines.roleNotePlaceholder')}
          disabled={busy}
          value={roleDraft ?? curRole}
          onChange={(e) => {
            setRoleDraft(e.target.value);
            if (roleErr && [...e.target.value.trim()].length <= 80) setRoleErr('');
          }}
          onBlur={commitRole}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
              e.preventDefault();
              commitRole();
            }
          }}
        />
      </label>
      <label className="machine-meta-field machine-meta-cap">
        <span className="machine-meta-label">{t('machines.maxWorkers')}</span>
        <input
          {...PLAIN}
          type="number"
          min={1}
          max={64}
          step={1}
          className="sinp mono"
          data-max-workers={idPrefix}
          aria-label={t('machines.maxWorkers')}
          aria-invalid={!!capErr}
          placeholder={t('machines.maxWorkersUnlimited')}
          disabled={busy}
          value={capDraft ?? curCap}
          onChange={(e) => {
            setCapDraft(e.target.value);
            setCapErr('');
          }}
          onBlur={commitCap}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
              e.preventDefault();
              commitCap();
            }
          }}
        />
      </label>
      {(roleErr || capErr) && (
        <span className="machine-meta-err" role="alert">
          {roleErr || capErr}
        </span>
      )}
    </div>
  );
}
/** Ticket 336: one line per machine after T3 Code's EnvironmentRow (idea only); its details open under it. */
export function MachineRow({ m, t, busy, isOpen, toggle, old, offer, projects, setFailed, acts }: { m: Machine; t: T; busy: boolean; isOpen: boolean; toggle: () => void; old: boolean; offer?: Alias; projects: string[]; setFailed?: { retry: () => void }; acts: RowActs }) {
  const [shown, setShown] = useState(false); // Diagnostics
  const [more, setMore] = useState(false);
  const [tested, setTested] = useState<boolean | null>(null);
  const [starting, setStarting] = useState(false);
  const [folder, setFolder] = useState('');
  const [folderBad, setFolderBad] = useState(false);
  const [asking, setAsking] = useState(false); // Full access asks once, in the row
  const [alertMap, setAlertMap] = useFeatureSetting(ALERT_MACHINES);
  const alertsMuted = !alertsOn(alertMap, m.machine);
  const toggleMuteAlerts = (muted: boolean) => {
    if (muted) {
      setAlertMap({ ...alertMap, [m.machine]: false });
    } else {
      setAlertMap(Object.fromEntries(Object.entries(alertMap).filter(([k]) => k !== m.machine)));
    }
  };
  const c = m.channel;
  const state = c?.state ?? 'unknown';
  const unknown = t('machines.unknown');
  const time = c?.since_ms ? new Date(c.since_ms).toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' }) : unknown;
  const words = old ? t('machines.v25.state.upOld') : t(`machines.v25.state.${state}` as Key, { time, remote: c?.remote_protocol ?? unknown, local: c?.local_protocol ?? unknown });
  const access = accessOf(m);
  const bound = Object.values(m.projects ?? {});
  // Bound folders first; "Type a folder…" (the empty value) shows today's typed field.
  const startOn = () => {
    const f = folder.trim();
    if (!plainPath(f)) return setFolderBad(true);
    acts.start(m.machine, f);
  };
  const pick = (v: Access) => (v === 'full-access' ? setAsking(true) : (setAsking(false), void acts.set(m.machine, { access: v })));
  const error = c?.error || m.error;
  return <article data-machine={m.machine} aria-label={m.machine} onKeyDown={(e) => { if (e.key === 'Escape' && isOpen && !e.nativeEvent.isComposing) { e.preventDefault(); e.currentTarget.querySelector<HTMLElement>('.machine-row')?.focus(); toggle(); } }}>
    {/* WebKit leaves a clicked button unfocused, and Esc only reaches this row from inside it. */}
    <button type="button" className="prv-row prv-hd go machine-row" aria-expanded={isOpen} aria-controls={isOpen ? `machine-detail-${m.machine}` : undefined} onClick={(e) => { e.currentTarget.focus(); toggle(); }}>
      {/* Ticket 378 (owner 11-09): one line, the Accounts row's columns (accounts.css .prv-row.prv-hd). */}
      <StrokeIcon name="server" />
      <span className="prv-nm"><span className="prv-name" title={m.machine}>{m.machine}</span></span>
      <span className="prv-meta machine-line">{m.role_note ? <><span className="machine-role">{m.role_note}</span>{' · '}</> : null}<span className="machine-mono">{`ssh ${m.machine}`}</span>{target(m) !== m.machine && <span className="machine-mono">{` · ${target(m)}`}</span>}{` · ${t('machines.nunchiro')} ${remoteText(c, t, unknown)}`}</span>
      <span className="prv-chips"><WorkerSummary t={t} active={m.active_workers} cap={m.max_workers} /><AccessPill t={t} access={access} /><span className="machine-count">{t('machinesAccess.foldersCount', { n: bound.length })}</span>{state === 'up' && c?.latency_ms !== undefined && <span className="machine-lat">{t('machines.v25.ms', { ms: c.latency_ms })}</span>}<Chip word={words} tone={old ? 'warn' : TONE[state]} /></span>
      <span />
      <span className="sctl"><Icon name={isOpen ? 'chevron-down' : 'chevron-right'} size={14} /></span>
    </button>
    {/* Shown with the row closed too: a pair that saved no access or folders must not go unseen. */}
    {setFailed && <p className="machine-setfail" role="alert"><span>{t('machinesAccess.setFailed', { alias: m.machine })}</span> <button type="button" className="machine-btn" disabled={busy} onClick={setFailed.retry}>{t('machinesAccess.retry')}</button></p>}
    {isOpen && <div className="machine-detail" id={`machine-detail-${m.machine}`}>
      <div className="machine-head">
        {state === 'up' && <button className="machine-btn primary" aria-expanded={starting} disabled={busy} onClick={() => { setStarting(!starting); setFolder(bound[0] ?? ''); setFolderBad(false); }}>{t('machinesAccess.newHere')}</button>}
        <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void acts.status(m.machine, false).then((r) => r && setTested(r.channel?.state === 'up'))}>{t('machines.test')}</button>
        <button className="machine-btn" aria-expanded={more} onClick={() => setMore(!more)}>{t('machinesAccess.more')}<span aria-hidden="true">{more ? ' ▾' : ' ▸'}</span></button>
        <button className="machine-btn danger" disabled={busy} aria-busy={busy || undefined} onClick={() => acts.remove(m.machine)}>{t('machines.remove')}</button></div>
      {more && <div className="machine-head machine-more">
        <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} onClick={() => void acts.status(m.machine, true)}>{t(state === 'up' ? 'machines.reconnect' : 'machines.connect')}</button>
        <button className="machine-btn" aria-expanded={shown} aria-controls={shown ? `diag-${m.machine}` : undefined} disabled={busy} aria-busy={busy || undefined} onClick={() => { setShown(!shown); if (!shown) void acts.status(m.machine, false); }}>{t('machines.v25.diagnostics')}{shown && <span aria-hidden="true"> ▾</span>}</button>
        <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} onClick={() => acts.terminal(m)}>{t('machines.terminal')}</button>
        <button className="machine-btn" disabled={busy} aria-busy={busy || undefined} onClick={() => acts.edit(m.machine, false)}>{t('machinesAccess.editAddress')}</button></div>}
      {starting && state === 'up' && <form className="machine-new" role="group" aria-label={t('machines.newSession')} onSubmit={(e) => { e.preventDefault(); startOn(); }}>
        {bound.length > 0 && <select className="sinp" aria-label={t('machinesAccess.startFolder')} value={bound.includes(folder) ? folder : ''} onChange={(e) => (setFolder(e.target.value), setFolderBad(false))}>{bound.map((f) => <option key={f} value={f}>{f}</option>)}<option value="">{t('machinesAccess.typeFolder')}</option></select>}
        {!bound.includes(folder) && <input {...PLAIN} className="sinp mono" aria-label={t('machines.newFolder', { alias: m.machine })} aria-invalid={folderBad} value={folder} autoFocus autoComplete="off" spellCheck={false} onChange={(e) => (setFolder(e.target.value), setFolderBad(false))} />}
        <button type="submit" className="machine-btn">{t('machines.newGo')}</button>
        {folderBad && <span role="alert">{t('machines.newFolderBad', { alias: m.machine })}</span>}
      </form>}
      <MachineMetaEditor t={t} idPrefix={m.machine} roleNote={m.role_note} maxWorkers={m.max_workers} busy={busy} onSave={(patch) => acts.setMeta(m.machine, patch)} />
      <div className="machine-mute-row" data-machine-mute={m.machine}>
        <div className="machine-mute-copy">
          <span className="machine-mute-label">{t('machines.muteAlerts')}</span>
          <span className="machine-mute-desc">{t('machines.muteAlertsDesc')}</span>
        </div>
        <Switch
          label={t('machines.muteAlertsFor', { alias: m.machine })}
          checked={alertsMuted}
          onChange={toggleMuteAlerts}
        />
      </div>
      <div className="machine-access-row"><Seg name={`access-${m.machine}`} label={t('machinesAccess.accessOf', { alias: m.machine })} value={asking ? 'full-access' : access} onChange={pick} options={ACCESS.map((a): [Access, string] => [a, t(`machinesAccess.level.${a}`)])} /></div>
      {asking && <div className="machine-confirm" role="group" aria-label={t('machinesAccess.level.full-access')}><p>{t('machinesAccess.fullAsk')}</p><button className="machine-btn danger" disabled={busy} onClick={() => { setAsking(false); void acts.set(m.machine, { access: 'full-access' }); }}>{t('machinesAccess.fullYes')}</button> <button className="machine-btn" onClick={() => setAsking(false)}>{t('machines.cancel')}</button></div>}
      <MachineFolders t={t} alias={m.machine} projects={projects} value={m.projects ?? {}} busy={busy} onSave={(projects) => acts.set(m.machine, { projects })} />
      <dl className="machine-kv">
        <dt>{t('machines.ssh')}</dt><dd className="machine-mono">{`${m.user || unknown}@${m.host || unknown}:${m.port || unknown}`}</dd>
        <dt>{t('machines.keys')}</dt><dd className="machine-mono">{m.keys.length ? m.keys.map((k, i) => <span key={`${i}-${k}`}>{k}{i < m.keys.length - 1 && <br />}</span>) : unknown}</dd>
        {/* Q10 (real SSH look 11-17): "unknown" read as a problem beside a connected machine; no key read, no line. */}
        {m.fingerprint && <><dt>{t('machines.hostKey')}</dt><dd className="machine-mono">{m.fingerprint}</dd></>}
        <dt>{t('machines.nunchiro')}</dt><dd>{c?.remote_version && state !== 'up' ? t('machines.v25.lastSeen', { version: c.remote_version }) : c?.remote_version ? t('machines.version', { version: c.remote_version, protocol: c.remote_protocol ?? unknown, local: c.local_protocol ?? unknown }) : unknown}</dd>
      </dl>
      {(state === 'version_mismatch' || (error && !shown)) && <div className="machine-problem" role="alert"><span>{state === 'version_mismatch' ? t('machines.mismatch', { alias: m.machine, protocol: c?.remote_protocol ?? unknown }) : <SshError t={t} text={error!} />}</span>
        {state !== 'version_mismatch' && !m.saved?.user && KEY_DENIED.test(error || '') && <>
          {m.user && <span>{` ${t('machines.loggedInAs', { user: m.user })}`}</span>}
          {offer && <button type="button" className="machine-btn" onClick={() => acts.offer(offer.name)}>{aliasText(t, offer)}</button>}
          <button type="button" className="machine-btn" onClick={() => acts.edit(m.machine, true)}>{t('machines.edit')}</button>
        </>}
      </div>}
      {(state === 'version_mismatch' || notFound(error)) && <FixCommand t={t} text={t(state === 'version_mismatch' ? 'machines.fixUpdate' : 'machines.fixInstall', { alias: m.machine })} />}
      {state !== 'version_mismatch' && KEY_DENIED.test(error || '') && <FixCommand t={t} text={t('machines.copyId')} command={`ssh-copy-id ${m.port && m.port !== 22 ? `-p ${m.port} ` : ''}${m.user ? `${m.user}@` : ''}${m.host || target(m)}`} />}
      {tested !== null && <p role="status" className={`machine-probe ${tested ? 'ok' : 'bad'}`}><span aria-hidden="true">{tested ? '✓ ' : '⚠ '}</span>{t(tested ? 'machines.reachable' : 'machines.notReachable')}</p>}
      {shown && <Diagnostics m={m} t={t} time={time} />}
    </div>}
  </article>;
}
/** The command to run on the remote yourself, with its own Copy. */
export function FixCommand({ t, text, command = INSTALL }: { t: T; text: string; command?: string }) {
  const [copied, setCopied] = useState<'ok' | 'failed' | null>(null);
  useEffect(() => { if (!copied) return; const id = setTimeout(() => setCopied(null), 3000); return () => clearTimeout(id); }, [copied]);
  return <div className="machine-fix">
    <p>{text}</p>
    <p><code className="machine-mono">{command}</code> <button className="machine-btn" onClick={() => void copyText(command).then((ok) => setCopied(ok ? 'ok' : 'failed'))}>{copied === 'ok' ? t('machines.v25.copied') : t('machines.fixCopy')}</button>{copied === 'failed' && <span role="status" className="machine-copy-failed"> {t('machines.v25.copyFailed')}</span>}</p>
  </div>;
}
type Hop = 'ok' | 'failed' | 'skipped';
const MARK = { ok: '✓', failed: '✕', skipped: '–' };
export function Diagnostics({ m, t, time }: { m: Machine; t: T; time: string }) {
  const [copied, setCopied] = useState<'ok' | 'failed' | null>(null);
  useEffect(() => { if (!copied) return; const id = setTimeout(() => setCopied(null), 3000); return () => clearTimeout(id); }, [copied]);
  const c = m.channel;
  const unknown = t('machines.unknown');
  const state = c?.state ?? 'unknown';
  // From what the channel already knows; a hop it never reached is "not checked".
  const sshHop: Hop = state === 'up' || state === 'version_mismatch' ? 'ok' : state === 'down' || state === 'reconnecting' ? 'failed' : 'skipped';
  // Later hops need a working ssh: after a failure they stay "not checked", whatever an earlier connection saw.
  const reached = sshHop === 'ok';
  const hops: [Key, Hop][] = [
    ['machines.v25.hop.config', m.host ? 'ok' : 'skipped'],
    ['machines.v25.hop.ssh', sshHop],
    ['machines.v25.hop.remote', reached && c?.remote_version ? 'ok' : 'skipped'],
    ['machines.v25.hop.window', !reached ? 'skipped' : state === 'version_mismatch' ? 'failed' : c?.remote_protocol !== undefined ? 'ok' : 'skipped'],
  ];
  const error = c?.error || m.error;
  const up = state === 'up';
  const remote = remoteText(c, t, unknown);
  // Only a live connection has a current latency.
  const latency = up && c?.latency_ms !== undefined ? t('machines.v25.ms', { ms: c.latency_ms }) : unknown;
  const text = [`${m.machine}: ${t(`machines.v25.state.${state}` as Key, { time, remote: c?.remote_protocol ?? unknown, local: c?.local_protocol ?? unknown })}`, `${t('machines.v25.lastError')}: ${error ?? unknown}`, `${t('machines.v25.latency')}: ${latency}`, `${t('machines.v25.remote')}: ${remote}`, `${t('machines.v25.thisMac')}: ${c?.local_protocol ?? unknown}`].join('\n');
  const copy = async () => setCopied((await copyText(text)) ? 'ok' : 'failed');
  return <div className="machine-diag" id={`diag-${m.machine}`} role="group" aria-label={t('machines.v25.diagnostics')}>
    <ul className="machine-hops">{hops.map(([label, hop]) => <li key={label} className={`machine-hop-${hop}`}><span className="machine-mark" aria-hidden="true">{MARK[hop]}</span>{hop === 'ok' ? t(label) : t(`machines.v25.hop.${hop}` as Key, { label: t(label) })}</li>)}</ul>
    <dl className="machine-kv">
      <dt>{t('machines.v25.lastError')}</dt><dd className="machine-mono">{error ?? unknown}</dd>
      <dt>{t('machines.v25.since')}</dt><dd>{time}</dd>
      <dt>{t('machines.v25.latency')}</dt><dd>{latency}</dd>
      <dt>{t('machines.v25.remote')}</dt><dd>{remote}</dd>
      <dt>{t('machines.v25.thisMac')}</dt><dd>{t('machines.v25.protocol', { protocol: c?.local_protocol ?? unknown })}</dd>
    </dl>
    <p><b>{t('machines.v25.try')}</b> {t('machines.v25.tryBody', { alias: m.machine })}</p>
    <p><button className="machine-btn" onClick={() => void copy()}>{copied === 'ok' ? t('machines.v25.copied') : t('machines.v25.copy')}</button>{copied === 'failed' && <span role="status" className="machine-copy-failed"> {t('machines.v25.copyFailed')}</span>}</p>
  </div>;
}

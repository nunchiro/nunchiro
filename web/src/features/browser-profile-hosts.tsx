// Settings > Browser: per-profile host allowlist editor and Bot browser profile bindings section.
import { PLAIN } from '../plainText';
import { useEffect, useState, type CSSProperties, type FormEvent } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { ErrorLine, rawError } from '../errors';
import type { Team, Teammate } from '../lead/lead';
import { Row, Sec, Select, Why } from '../settings/shell/Row';

export const BUILT_IN = 'default';
export const HOSTS_MAX = 64;
const HOST_MAX = 253;

export type Profile = { id: string; name: string; hosts?: string[] };
export type BotBinding = { profile_id: string; epoch?: number };
export type BotBindingsMap = Record<string, BotBinding>;

const LINE: CSSProperties = { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 6, marginTop: 6 };
const LIST: CSSProperties = { listStyle: 'none', padding: 0, margin: '6px 0 0', display: 'flex', flexWrap: 'wrap', gap: 6 };
const ITEM: CSSProperties = { display: 'inline-flex', alignItems: 'center', gap: 4 };
const GROW: CSSProperties = { flex: 1, minWidth: 160 };

/** Mirrors `nunchiro_core::browser::normalize_host` for immediate client feedback; core validates authoritatively. */
export function normalizeProfileHost(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > HOST_MAX) return null;
  if (!/^[\x21-\x7e]+$/.test(trimmed) || /[*\/\\?#@%]/.test(trimmed)) return null;
  const lower = trimmed.toLowerCase();

  if (lower.includes(':')) {
    let inner = lower;
    if (lower.startsWith('[')) {
      if (!lower.endsWith(']')) return null;
      inner = lower.slice(1, -1);
    } else if (lower.includes('[') || lower.includes(']')) {
      return null;
    }
    if (!inner || inner.includes('[') || inner.includes(']')) return null;
    try {
      const u = new URL(`http://[${inner}]/`);
      if (u.port || !u.hostname.startsWith('[') || !u.hostname.endsWith(']')) return null;
      return u.hostname;
    } catch {
      return null;
    }
  }

  if (lower.includes('[') || lower.includes(']')) return null;
  const hasTrailingDot = lower.endsWith('.');
  const stripped = hasTrailingDot ? lower.slice(0, -1) : lower;
  if (!stripped || stripped.startsWith('.') || stripped.endsWith('.')) return null;

  const v4 = stripped.split('.');
  if (v4.length === 4 && v4.every((o) => /^(0|[1-9]\d{0,2})$/.test(o) && Number(o) <= 255)) {
    return hasTrailingDot ? null : stripped;
  }

  if (stripped === 'localhost') return 'localhost';

  const labels = stripped.split('.');
  if (labels.length < 2) return null;
  for (const label of labels) {
    if (!label || label.length > 63 || label.startsWith('-') || label.endsWith('-') || !/^[a-z0-9-]+$/.test(label)) {
      return null;
    }
  }
  if (!/[a-z]/.test(labels[labels.length - 1]!)) return null;
  if (PUBLIC_SUFFIXES.has(stripped)) return null;
  return stripped;
}

const PUBLIC_SUFFIXES = new Set([
  'co.uk', 'org.uk', 'ac.uk', 'gov.uk',
  'com.au', 'net.au', 'org.au',
  'co.jp', 'ne.jp', 'or.jp',
  'co.kr', 'or.kr',
  'com.cn', 'com.tw', 'com.br', 'co.nz', 'co.in',
  'github.io', 'pages.dev', 'netlify.app', 'vercel.app',
  'herokuapp.com', 'appspot.com', 'cloudfront.net', 'amazonaws.com',
  'web.app', 'firebaseapp.com', 'blogspot.com', 'workers.dev',
  'azurewebsites.net', 's3.amazonaws.com', 'fly.dev', 'onrender.com',
  'railway.app', 'up.railway.app', 'supabase.co', 'glitch.me', 'replit.dev',
]);

export function cleanHosts(list: unknown): string[] {
  if (!Array.isArray(list)) return [];
  const out: string[] = [];
  for (const item of list) {
    if (typeof item !== 'string') continue;
    const norm = normalizeProfileHost(item);
    if (norm && !out.includes(norm) && out.length < HOSTS_MAX) out.push(norm);
  }
  return out;
}

export function cleanBotBindings(raw: unknown): BotBindingsMap {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
  const out: BotBindingsMap = {};
  for (const [botId, entry] of Object.entries(raw as Record<string, unknown>)) {
    if (!botId || !entry || typeof entry !== 'object' || Array.isArray(entry)) continue;
    const rec = entry as Record<string, unknown>;
    const pid = typeof rec.profile_id === 'string' ? rec.profile_id : typeof rec.profile === 'string' ? rec.profile : '';
    if (!pid || pid === BUILT_IN || pid === 'you') continue;
    out[botId] = {
      profile_id: pid,
      ...(typeof rec.epoch === 'number' ? { epoch: rec.epoch } : {}),
    };
  }
  return out;
}

export function ProfileHostsEditor({
  t,
  profile,
  displayName,
  onSaveHosts,
}: {
  t: T;
  profile: Profile;
  displayName: string;
  onSaveHosts: (hosts: string[]) => Promise<boolean>;
}) {
  const hosts = profile.hosts ?? [];
  const [draft, setDraft] = useState('');
  const [bad, setBad] = useState('');
  const full = hosts.length >= HOSTS_MAX;
  const whyFullId = `why-bprofile-hosts-${profile.id}`;

  const add = (e: FormEvent) => {
    e.preventDefault();
    if (full) return;
    const norm = normalizeProfileHost(draft);
    if (!norm) {
      setBad(t('bprofiles.hostBad'));
      return;
    }
    setBad('');
    if (hosts.includes(norm)) {
      setDraft('');
      return;
    }
    void onSaveHosts([...hosts, norm]).then((ok) => {
      if (ok) setDraft('');
    });
  };

  return (
    <div data-profile-hosts-box={profile.id}>
      {hosts.length === 0 ? (
        <p className="sds" style={{ marginTop: 6 }}>
          {t('bprofiles.hostsEmpty')}
        </p>
      ) : (
        <ul aria-label={t('bprofiles.hostsListLabel', { name: displayName })} style={LIST}>
          {hosts.map((h) => (
            <li key={h} style={ITEM}>
              <code>{h}</code>
              <button
                type="button"
                className="btn"
                aria-label={t('bprofiles.removeHost', { host: h, name: displayName })}
                onClick={() => void onSaveHosts(hosts.filter((x) => x !== h))}
              >
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
      {full && <Why id={whyFullId} reason={t('bprofiles.hostsMax', { n: HOSTS_MAX })} />}
      <form onSubmit={add} style={LINE}>
        <input
          {...PLAIN}
          className="sinp"
          style={GROW}
          aria-label={t('bprofiles.addHostLabel', { name: displayName })}
          aria-invalid={!!bad}
          data-profile-host-input={profile.id}
          placeholder="example.com"
          value={draft}
          spellCheck={false}
          disabled={full}
          aria-describedby={full ? whyFullId : undefined}
          onChange={(e) => (setDraft(e.target.value), setBad(''))}
        />
        <button
          type="submit"
          className="btn withicon"
          aria-label={`${t('bprofiles.addHostBtn')}: ${displayName}`}
          disabled={full || !draft.trim()}
          aria-describedby={full ? whyFullId : undefined}
          data-idle={(!full && !draft.trim()) || undefined}
        >
          <Icon name="plus" size={14} />
          {t('bprofiles.addHostBtn')}
        </button>
      </form>
      <p className="sds" style={{ marginTop: 4 }}>
        {t('bprofiles.hostsHint')}
      </p>
      {bad && (
        <p className="sds" role="alert">
          {bad}
        </p>
      )}
    </div>
  );
}

export function BotProfileBindings({
  core,
  t,
  profiles,
  bindings,
  isSealed,
  agentDefaultRead,
  waits,
  saveError,
  retry,
  onChangeBinding,
}: {
  core: CoreClient;
  t: T;
  profiles: Profile[];
  bindings: BotBindingsMap;
  isSealed: boolean;
  agentDefaultRead: boolean;
  waits: boolean; // the page is about to read the bindings again
  saveError: string;
  retry?: () => void;
  onChangeBinding: (botId: string, profileId: string | null) => Promise<boolean>;
}) {
  const [bots, setBots] = useState<Teammate[]>([]);
  const [teamError, setTeamError] = useState('');

  useEffect(() => {
    let live = true;
    void core.request({ op: 'team_list' }).then(
      (r) => {
        if (!live) return;
        setBots(((r as Team | null)?.teammates ?? []).slice());
        setTeamError('');
      },
      (e) => {
        if (!live) return;
        setBots([]);
        setTeamError(rawError(e));
      },
    );
    return () => {
      live = false;
    };
  }, [core]);

  const namedProfiles = profiles.filter((p) => p.id !== BUILT_IN);
  const byId = new Map(namedProfiles.map((p) => [p.id, p]));
  const knownBotIds = new Set(bots.map((b) => b.id));
  const orphanIds = Object.keys(bindings).filter((id) => !knownBotIds.has(id));
  const blockedShared = !isSealed;
  const whySharedId = 'why-bot-profiles-shared';

  return (
    <Sec id="h-bot-profiles" title={t('bprofiles.botsTitle')} lede={t('bprofiles.botsLede')}>
      {agentDefaultRead && blockedShared && (
        <p className="conflict" role="alert" id={whySharedId} data-why={whySharedId} data-field="bot-profiles-disabled">
          {t('bprofiles.botsDisabledWarning')}
        </p>
      )}
      {bots.length === 0 && orphanIds.length === 0 ? (
        <Row setting="browserBotProfiles" label={t('bprofiles.botsEmptyLabel')} desc={t('bprofiles.botsEmptyDesc')} />
      ) : (
        <>
          {bots.map((bot, idx) => {
            const boundId = bindings[bot.id]?.profile_id ?? '';
            const boundProfile = boundId ? byId.get(boundId) : undefined;
            const hosts = boundProfile?.hosts ?? [];
            const noProfiles = namedProfiles.length === 0 && !boundId;
            const whyNoProfilesId = `why-bot-profiles-none-${bot.id}`;
            // In Shared mode, unbound bots cannot bind a new profile, while currently bound bots remain enabled ONLY to unbind ("").
            const disabled = waits || (blockedShared && !boundId) || noProfiles;
            const describedBy = blockedShared ? (agentDefaultRead ? whySharedId : undefined) : noProfiles ? whyNoProfilesId : undefined;
            const desc = !boundId
              ? t('bprofiles.botUnboundDesc')
              : hosts.length > 0
                ? t('bprofiles.botBoundHosts', { hosts: hosts.join(', ') })
                : t('bprofiles.botBoundNoHosts');
            return (
              <Row
                key={bot.id}
                setting={idx === 0 ? 'browserBotProfiles' : `browserBotProfile-${bot.id}`}
                label={bot.name}
                desc={desc}
                why={!blockedShared && noProfiles ? <Why id={whyNoProfilesId} reason={t('bprofiles.botsNeedProfile')} /> : undefined}
                control={
                  <Select
                    value={boundProfile ? boundId : ''}
                    label={t('bprofiles.botSelectLabel', { name: bot.name })}
                    setting={idx === 0 ? 'browserBotProfiles' : undefined}
                    disabled={disabled}
                    describedBy={describedBy}
                    onChange={(v) => void onChangeBinding(bot.id, v || null)}
                  >
                    <option value="">{t('bprofiles.botUnbound')}</option>
                    {namedProfiles.map((p) => (
                      <option key={p.id} value={p.id} disabled={blockedShared && p.id !== boundId}>
                        {p.name || p.id}
                      </option>
                    ))}
                  </Select>
                }
              />
            );
          })}
          {orphanIds.map((botId) => {
            const boundId = bindings[botId]?.profile_id ?? '';
            const boundProfile = boundId ? byId.get(boundId) : undefined;
            return (
              <Row
                key={botId}
                setting={`browserBotProfile-${botId}`}
                label={t('bprofiles.botRemovedName', { name: botId })}
                desc={boundProfile ? boundProfile.name || boundProfile.id : boundId}
                control={
                  <button
                    type="button"
                    className="btn"
                    disabled={waits}
                    onClick={() => void onChangeBinding(botId, null)}
                  >
                    {t('bprofiles.botUnbind')}
                  </button>
                }
              />
            );
          })}
        </>
      )}
      {teamError && <ErrorLine t={t} error={teamError} className="sds" />}
      {saveError && <ErrorLine t={t} error={saveError} retry={retry} className="sds" />}
    </Sec>
  );
}

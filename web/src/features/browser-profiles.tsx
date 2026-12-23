// Ticket 264 (needs 198, G05): Settings › In-app browser › Profiles. A profile is a cookie jar that spaces share (ego lite);
// the store is the core's `browser.profiles` feature, checked again by the app on every read (view.rs `Profiles`).
// Add, rename, allowed hosts, bot bindings and set default are core features. Clear and remove touch WebKit's store,
// so they are commands of this window only (browser/mod.rs), and each waits for the click on its sheet.
// The list and "Add profile" follow T3 Code (IntegrationsSettings.tsx:1358, AuthorizedClientsSettings.tsx:938, MIT License,
// Copyright (c) 2026 T3 Tools Inc.) and Orca (BrowserSessionCookiesSection.tsx:82, MIT License, Copyright (c) 2026 Lovecast
// Inc.): the list pattern and wording only; the rows are this app's row kit (final.html builders).
import { PLAIN } from '../plainText';
import { useEffect, useRef, useState, type CSSProperties, type FormEvent } from 'react';
import type { CoreClient } from '../api';
import type { T } from '../i18n';
import { imeKey } from '../keys';
import { Icon } from '../icons/Icon';
import { StopAsk } from '../NewSession';
import { ErrorLine, rawError } from '../errors';
import { invoke } from '../pane/browser/control/bridge';
import { inApp } from '../pane/browser/view/bridge';
import { Reset, Row, Sec, Seg, Why } from '../settings/shell/Row';
import { CHANGED, useCoreFeature } from '../settings/useFeatureSetting';
import { PAGE, SECTIONS } from './browser-prefs';
import {
  BUILT_IN,
  BotProfileBindings,
  ProfileHostsEditor,
  cleanBotBindings,
  cleanHosts,
  type BotBindingsMap,
  type Profile,
} from './browser-profile-hosts';
import { registerSettingsSection } from './registry';

const ID = /^[a-z0-9-]{1,32}$/;
const NAME_MAX = 40;
const PROFILES_MAX = 16;

type Stored = { default?: string; list?: Profile[] };
type Asked = { kind: 'clear' | 'remove'; profile: Profile };

/** The built-in profile first, then the stored rows the app would accept (preserving `hosts`). */
const rowsOf = (s: Stored): Profile[] => {
  const list = (Array.isArray(s.list) ? s.list : [])
    .filter((p) => !!p && ID.test(String(p.id)) && typeof p.name === 'string')
    .map((p): Profile => {
      const hosts = p.id === BUILT_IN ? [] : cleanHosts(p.hosts);
      return hosts.length ? { id: p.id, name: p.name, hosts } : { id: p.id, name: p.name };
    });
  return [list.find((p) => p.id === BUILT_IN) ?? { id: BUILT_IN, name: '' }, ...list.filter((p) => p.id !== BUILT_IN)];
};

const serializeList = (list: Profile[]): Profile[] =>
  list
    .filter((p) => p.id !== BUILT_IN || p.name)
    .map((p) => {
      const hosts = p.id === BUILT_IN ? [] : cleanHosts(p.hosts);
      return hosts.length ? { id: p.id, name: p.name, hosts } : { id: p.id, name: p.name };
    });

// shortcut: layout only, inline (no colour or size), as browser-prefs.tsx; a stylesheet when this page has its own.
const LINE: CSSProperties = { display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 6 };

function Profiles({ core, t }: { core: CoreClient; t: T }) {
  const [stored, setStored, readError, readRetry, , , reread] = useCoreFeature<Stored>('browser.profiles', {});
  const [agentDefault, setAgentDefault, agentDefaultError, agentDefaultRetry, agentDefaultRead] = useCoreFeature<string>('browser.agent_default', 'built-in');
  const [rawBotProfiles, setRawBotProfiles, botProfilesError, botProfilesRetry, , , rereadBots] = useCoreFeature<BotBindingsMap>('browser.bot_profiles', {});
  const [live, setLive] = useState<Record<string, number>>({});
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState('');
  const [renaming, setRenaming] = useState<string | null>(null);
  const [asked, setAsked] = useState<Asked | null>(null);
  const [error, setError] = useState('');
  const [done, setDone] = useState('');
  const [switching, setSwitching] = useState(0);
  const app = inApp();
  // The name field saves again when it loses focus: kept open, it would then rename over the newer list.
  useEffect(() => void (readError === CHANGED && setRenaming(null)), [readError]);
  const refused = useRef<string | null>(null); // the refused name: leaving the field does not send it again
  const rows = rowsOf(stored);
  const current = rows.some((p) => p.id === stored.default) ? stored.default! : BUILT_IN;
  const isSealed = agentDefault === 'sealed';
  const botBindings = cleanBotBindings(rawBotProfiles);
  const boundProfileIds = new Set(Object.values(botBindings).map((b) => b.profile_id));
  const nameOf = (p: Profile) => p.name || t('bprofiles.builtIn');
  const full = rows.length >= PROFILES_MAX;

  const refresh = () => {
    if (!app) return;
    void invoke<{ list: (Profile & { live: number })[] } | null>('browser_profiles', { space: null })
      .then((r) => r && setLive(Object.fromEntries(r.list.map((p) => [p.id, p.live]))))
      .catch(() => {});
  };
  useEffect(refresh, [app]);

  const syncBindings = () => {
    if (!app) return;
    void invoke('browser_sync_profile_bindings', {}).then(refresh, (x) => setError(rawError(x)));
  };

  const setAgentMode = (mode: string) => {
    setError('');
    setDone('');
    // The core gives every binding a new epoch when the default goes back to sealed. A binding changed before this page has
    // read them again would be refused as another window's change, so the bindings wait until then.
    setSwitching((n) => n + 1);
    void setAgentDefault(mode).then(async (ok) => {
      const read = ok && rereadBots();
      if (ok && app) {
        if (mode === 'sealed') void invoke('browser_close_legacy_agent_views', {}).then(syncBindings, (x) => setError(rawError(x)));
        else syncBindings();
      }
      await read;
      setSwitching((n) => n - 1);
    });
  };

  const write = (list: Profile[], fallback = current) => setStored({ default: fallback, list: serializeList(list) });
  // The typed name goes only once the core took it: a refused write keeps it, with the error under the list.
  const add = (e: FormEvent) => {
    e.preventDefault();
    const name = draft.trim().slice(0, NAME_MAX);
    if (!name) return;
    void write([...rows, { id: `p-${crypto.randomUUID().slice(0, 8)}`, name }]).then((ok) => ok && (setDraft(''), setAdding(false)));
  };
  const rename = (p: Profile, text: string) => {
    const name = text.trim().slice(0, NAME_MAX);
    if (!name || name === p.name) return setRenaming(null);
    void write(rows.map((x) => (x.id === p.id ? { ...x, name } : x))).then((ok) => (ok ? setRenaming(null) : (refused.current = text)));
  };
  const saveHosts = async (p: Profile, hosts: string[]) => {
    setError('');
    setDone('');
    const ok = await write(rows.map((x) => (x.id === p.id ? { ...x, hosts } : x)));
    if (ok) syncBindings();
    return ok;
  };
  const changeBotBinding = async (botId: string, profileId: string | null) => {
    setError('');
    setDone('');
    const next: BotBindingsMap = {};
    for (const [k, v] of Object.entries(botBindings)) {
      if (k !== botId) next[k] = { profile_id: v.profile_id };
    }
    if (profileId) next[botId] = { profile_id: profileId };
    const ok = await setRawBotProfiles(next);
    if (ok) syncBindings();
    return ok;
  };
  /** Runs only from the sheet's confirm button. */
  const confirm = ({ kind, profile }: Asked) => {
    setError('');
    invoke(kind === 'clear' ? 'browser_profile_clear' : 'browser_profile_remove', { profile: profile.id }).then(
      () => {
        setAsked(null);
        setDone(t(kind === 'clear' ? 'bprofiles.cleared' : 'bprofiles.removed', { name: nameOf(profile) }));
        if (kind === 'remove') void reread(); // the app wrote the list
        refresh();
      },
      (x) => {
        setError(rawError(x));
        if (kind === 'remove') void reread(); // refused on a changed list: show that list
      },
    );
  };

  return (
    <>
      <Sec id="h-agent-browser-default" title={t('bprofiles.agentDefaultLabel')}>
        <Row
          setting="browserAgentDefault"
          label={t('bprofiles.agentDefaultLabel')}
          reset={<Reset t={t} label={t('bprofiles.agentDefaultLabel')} show={agentDefaultRead && !isSealed} run={() => setAgentMode('sealed')} />}
          desc={t(isSealed ? 'bprofiles.agentDefaultSealedDesc' : 'bprofiles.agentDefaultSharedDesc')}
          control={
            <Seg
              name="bprofiles-agent-default"
              label={t('bprofiles.agentDefaultLabel')}
              setting="browserAgentDefault"
              value={isSealed ? 'sealed' : 'built-in'}
              onChange={setAgentMode}
              options={[
                ['sealed', t('bprofiles.agentDefaultSealed')],
                ['built-in', t('bprofiles.agentDefaultShared')],
              ]}
            />
          }
        />
        {agentDefaultRead && !isSealed && (
          <p className="conflict" role="alert" data-field="agent-browser-shared">
            {t('bprofiles.agentDefaultWarning')}
          </p>
        )}
        {agentDefaultError && <ErrorLine t={t} error={agentDefaultError} retry={agentDefaultRetry} className="sds" />}
      </Sec>
      <Sec
        id="h-bprofiles"
        title={t('bprofiles.title')}
        lede={
          <>
            {t('bprofiles.lede')}
            {full && <Why id="why-bprofiles-max" reason={t('settingsWhy.profilesMax', { n: PROFILES_MAX })} />}
          </>
        }
        action={
          <button type="button" className="btn withicon" data-setting="browserProfiles" aria-expanded={adding} disabled={full} aria-describedby={full ? 'why-bprofiles-max' : undefined} onClick={() => setAdding(!adding)}>
            <Icon name="plus" size={14} />
            {t('bprofiles.add')}
          </button>
        }
      >
        {rows.map((p) => {
          const open = live[p.id] ?? 0;
          const bound = p.id !== BUILT_IN && boundProfileIds.has(p.id);
          // Ticket 475: Clear and Remove touch WebKit's store, which only the app has; Remove and Make default also wait for bound bots.
          const whyId = `why-bprofile-${p.id}`;
          const whyBoundId = `why-bprofile-bound-${p.id}`;
          const why = !app
            ? t('settingsWhy.needsApp')
            : bound
              ? t('bprofiles.removeBound')
              : open > 0 && p.id !== BUILT_IN
                ? t('bprofiles.removeBusy')
                : null;
          const makeDefaultWhyId = bound ? (app ? whyId : whyBoundId) : undefined;
          return (
            <Row
              key={p.id}
              top={p.id !== BUILT_IN}
              setting={`browserProfile-${p.id}`}
              label={nameOf(p)}
              chip={p.id === current ? <span className="chip">{t('bprofiles.defaultChip')}</span> : undefined}
              desc={open ? t(open === 1 ? 'bprofiles.live1' : 'bprofiles.live', { n: open }) : t('bprofiles.idle')}
              why={
                (why || (!app && bound)) ? (
                  <>
                    {why && <Why id={whyId} reason={why} />}
                    {!app && bound && <Why id={whyBoundId} reason={t('bprofiles.removeBound')} />}
                  </>
                ) : undefined
              }
              extra={
                p.id !== BUILT_IN ? (
                  <ProfileHostsEditor t={t} profile={p} displayName={nameOf(p)} onSaveHosts={(hosts) => saveHosts(p, hosts)} />
                ) : undefined
              }
              control={
                <div style={LINE}>
                  {renaming === p.id ? (
                    <input {...PLAIN}
                      className="sinp"
                      autoFocus
                      aria-label={t('bprofiles.renameLabel', { name: nameOf(p) })}
                      defaultValue={p.name}
                      maxLength={NAME_MAX}
                      onChange={() => (refused.current = null)}
                      onBlur={(e) => e.target.value !== refused.current && rename(p, e.target.value)}
                      onKeyDown={(e) => {
                        if (imeKey(e)) return void (e.key === 'Escape' && e.stopPropagation());
                        if (e.key === 'Enter') rename(p, e.currentTarget.value);
                        if (e.key === 'Escape') (e.stopPropagation(), setRenaming(null));
                      }}
                    />
                  ) : (
                    <button type="button" className="btn" aria-label={`${t('bprofiles.rename')}: ${nameOf(p)}`} onClick={() => ((refused.current = null), setRenaming(p.id))}>
                      {t('bprofiles.rename')}
                    </button>
                  )}
                  {p.id !== current && (
                    <button
                      type="button"
                      className="btn"
                      aria-label={`${t('bprofiles.makeDefault')}: ${nameOf(p)}`}
                      disabled={bound}
                      aria-describedby={makeDefaultWhyId}
                      onClick={() => void write(rows, p.id)}
                    >
                      {t('bprofiles.makeDefault')}
                    </button>
                  )}
                  <button type="button" className="btn" aria-label={`${t('bprofiles.clear')}: ${nameOf(p)}`} disabled={!app} aria-describedby={!app ? whyId : undefined} onClick={() => (setError(''), setDone(''), setAsked({ kind: 'clear', profile: p }))}>
                    {t('bprofiles.clear')}
                  </button>
                  {p.id !== BUILT_IN && (
                    <button type="button" className="btn" aria-label={`${t('bprofiles.remove')}: ${nameOf(p)}`} disabled={!app || open > 0 || bound} aria-describedby={why ? whyId : undefined} onClick={() => (setError(''), setDone(''), setAsked({ kind: 'remove', profile: p }))}>
                      {t('bprofiles.remove')}
                    </button>
                  )}
                </div>
              }
            />
          );
        })}
        {adding && (
          <Row
            label={t('bprofiles.nameLabel')}
            control={
              <form onSubmit={add} style={LINE}>
                <input {...PLAIN} className="sinp" autoFocus aria-label={t('bprofiles.nameLabel')} value={draft} maxLength={NAME_MAX} onChange={(e) => setDraft(e.target.value)} onKeyDown={(e) => {
                  // The form submits on Enter by the browser's own step, so the IME's Enter is refused, not only ignored.
                  if (imeKey(e)) return void (e.key === 'Escape' ? e.stopPropagation() : e.key === 'Enter' && e.preventDefault());
                  if (e.key === 'Escape') (e.stopPropagation(), setAdding(false));
                }} />
                <button type="submit" className="btn" disabled={!draft.trim()} data-idle={!draft.trim() || undefined}>
                  {t('bprofiles.addConfirm')}
                </button>
              </form>
            }
          />
        )}
        {(readError || (error && !asked)) && <ErrorLine t={t} error={readError || error} retry={readRetry} className="sds" />}
        {done && (
          <p className="sds" role="status">
            {done}
          </p>
        )}
        {asked && (
          <StopAsk
            name={nameOf(asked.profile)}
            error={error}
            onCancel={() => (setError(''), setAsked(null))}
            onStop={() => confirm(asked)}
            words={
              asked.kind === 'clear'
                ? { title: t('bprofiles.clearTitle', { name: nameOf(asked.profile) }), text: t('bprofiles.clearText'), cancel: t('bprofiles.keep'), stop: t('bprofiles.clearConfirm') }
                : { title: t('bprofiles.removeTitle', { name: nameOf(asked.profile) }), text: t('bprofiles.removeText'), cancel: t('bprofiles.keep'), stop: t('bprofiles.removeConfirm') }
            }
          />
        )}
      </Sec>
      <BotProfileBindings
        core={core}
        t={t}
        profiles={rows}
        bindings={botBindings}
        isSealed={isSealed}
        agentDefaultRead={agentDefaultRead}
        waits={switching > 0}
        saveError={botProfilesError}
        retry={botProfilesRetry}
        onChangeBinding={changeBotBinding}
      />
    </>
  );
}

registerSettingsSection({
  page: PAGE,
  id: SECTIONS.profiles,
  order: 30,
  fields: [
    { key: 'browserProfiles', at: '[data-setting="browserProfiles"]' },
    { key: 'browserAgentDefault', at: '[data-setting="browserAgentDefault"]' },
    { key: 'browserBotProfiles', at: '#h-bot-profiles' },
  ],
  render: ({ core, t }) => <Profiles core={core} t={t} />,
});

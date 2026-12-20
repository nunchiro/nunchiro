// The Mac apps agents may ask to use: how far each app's bots go on their own, who starts without a card, and what asks no
// more. The core keeps it sealed (crates/nunchiro-core/src/hands/authority.rs): a file that does not verify counts for
// nothing, and the first row says so until the owner confirms it. The sign-ins saved for such apps follow.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { CoreClient } from '../../api';
import { Face } from '../../bots/Face';
import type { Bot } from '../../bots/bots';
import { plain } from '../../chat/pending';
import { ErrorLine, rawError } from '../../errors';
import { runningApps, takeWantedBot, useMacApps, type Change, type Claim, type MacApp, type MacAppLease, type MacAppsPage } from '../../hands/macapps/macApps';
import { AppIcon, Item, Pop, PROFILE, StartChip } from '../../hands/macapps/parts';
import { Icon } from '../../icons/Icon';
import type { Key, T } from '../../i18n';
import { useTeam, type Team } from '../../lead/lead';
import { sessionName } from '../../sessionNames';
import type { Session } from '../../types';
import { push as pushUndo } from '../../undo/store';
import type { HandsProfile } from '../../wire/hands.gen';
import { openHands } from '../agents/open';
import { Row, Sec, Seg, Switch } from '../shell/Row';
import { SavedSignIns } from './SavedSignIns';

const FULL: Record<HandsProfile, Key> = { careful: 'hands.apps.careful', smooth: 'hands.apps.smooth', trusted_app: 'hands.apps.trustedFull' };
const LIMIT: Record<HandsProfile, Key> = { careful: 'hands.apps.carefulLimit', smooth: 'hands.apps.smoothLimit', trusted_app: 'hands.apps.trustedLimit' };
const WHAT: Record<HandsProfile, Key> = { careful: 'hands.apps.carefulWhat', smooth: 'hands.apps.smoothWhat', trusted_app: 'hands.apps.trustedWhat' };
const PROFILES: HandsProfile[] = ['careful', 'smooth', 'trusted_app'];
const WEB_OFF: ReadonlySet<HandsProfile> = new Set(['trusted_app']);
const WHY = 'why-mac-apps';
type View = 'app' | 'bot';
/** What the rows need from the section: the page, the names, and the ways to change something. */
type Ctx = { core: CoreClient; t: T; page: MacAppsPage; team: Team; sessions: Session[]; locked: boolean; change: (c: Change) => Promise<boolean>; stop: (app: MacApp, lease: MacAppLease, who: string) => void; removeApp: (app: MacApp) => void; removeBot: (app: MacApp, bot: string, auto: boolean) => void };

const botOf = (team: Team, id: string) => team.bots?.find((b) => b.id === id);
const botName = (team: Team, id: string) => plain(botOf(team, id)?.name ?? id);
const BotFace = ({ t, team, bot, size }: { t: T; team: Team; bot: Bot | undefined; size: number }) =>
  bot ? <Face t={t} face={bot.face} name={bot.name} eyes="rest" size={size} botId={bot.id} sidecar={team.faces?.[bot.id]} /> : <Icon name="person" size={14} />;

export function MacApps({ core, t, sessions }: { core: CoreClient; t: T; sessions: Session[] }) {
  const { page, error, read, change, act } = useMacApps(core);
  const team = useTeam(core, true);
  const [view, setView] = useState<View>('app');
  const [open, setOpen] = useState<string[]>([]);
  const [note, setNote] = useState('');
  const root = useRef<HTMLDivElement>(null);
  // A row or chip that goes takes the focus with it: the control named here gets it instead.
  const next = useRef('');
  useEffect(() => {
    const to = next.current;
    next.current = '';
    if (to && (!document.activeElement || document.activeElement.contains(root.current))) root.current?.closest('.ssec')?.querySelector<HTMLElement>(to)?.focus();
  }, [page, view]);
  // Opened from a bot's page: by bot, with that bot's row in view.
  const bot = useRef('');
  useEffect(() => {
    bot.current ||= takeWantedBot();
    if (bot.current) setView('bot');
  }, []);
  useEffect(() => {
    const row = bot.current && root.current?.querySelector<HTMLElement>(`li[data-bot="${CSS.escape(bot.current)}"]`);
    if (!row) return;
    bot.current = '';
    requestAnimationFrame(() => row.scrollIntoView({ block: 'center' }));
  });
  const mark = (m: string) => `[data-ma="${CSS.escape(m)}"]`;
  const did = (ok: boolean, words: string) => setNote(ok ? words : '');
  const locked = page?.standing !== 'sealed';
  const ctx: Ctx | null = page && {
    core, t, page, team, sessions, locked,
    change: (c) => (setNote(''), change(c)),
    // The row's chat and app go too: a lease that replaced the row since it was shown still ends.
    stop: (app, l, who) => void act('hands_lease_revoke', { lease_id: l.lease_id, session_id: l.session_id, bundle_id: app.bundle_id }).then((ok) => did(ok, t('hands.apps.stopped', { who, app: plain(app.name) }))),
    removeApp: (app) => {
      next.current = mark('add-app');
      void act('hands_app_revoke', { bundle_id: app.bundle_id }).then((ok) => did(ok, t('hands.apps.appRemoved', { app: plain(app.name) })));
    },
    removeBot: (app, bot, auto) => {
      setNote('');
      next.current = mark(view === 'app' ? `add-bot:${app.bundle_id}` : `add-app:${bot}`);
      const set = (start: 'auto' | 'ask' | 'remove') => change({ kind: 'bot', bundle_id: app.bundle_id, bot, start });
      const ended = app.leases.some((l) => l.bot === bot);
      void set('remove').then((ok) => ok && pushUndo({ label: t(ended ? 'hands.apps.botRemovedLive' : 'hands.apps.botRemoved', { bot: botName(team, bot), app: plain(app.name) }), undo: () => set(auto ? 'auto' : 'ask') }));
    },
  };
  const fold = (bundle: string) => setOpen((o) => (o.includes(bundle) ? o.filter((b) => b !== bundle) : [...o, bundle]));
  const show = (bundle: string) => {
    setOpen((o) => [...new Set([...o, bundle])]);
    next.current = mark(`fold:${bundle}`);
    setView('app');
  };
  return (
    <Sec
      id="h-mac-apps"
      className="ma"
      title={t('hands.apps.title')}
      help={t('hands.apps.lede')}
      action={
        <>
          <Seg name="mac-apps-view" setting="macApps" label={t('hands.apps.view')} value={view} options={[['app', t('hands.apps.byApp')], ['bot', t('hands.apps.byBot')]]} onChange={setView} />
          <Pop className="btn" end label={t('hands.apps.addRunning')} mark="add-app" disabled={!page} trigger={<><Icon name="plus" size={12} />{t('hands.apps.addRunning')}</>}>
            {(close) => <Running core={core} t={t} add={(bundle_id) => (close(), setView('app'), setNote(''), void change({ kind: 'add', bundle_id }))} />}
          </Pop>
          <button type="button" className="btn q" data-ma="open-hands" onClick={openHands}>
            {t('hands.apps.openHands')}
          </button>
        </>
      }
    >
      <div ref={root}>
        <ErrorLine t={t} error={error} retry={page ? undefined : () => void read()} className="err" />
        {ctx && locked && <SealRow {...ctx} />}
        {note && (
          <p className="ma-note" role="status">
            <Icon name="check" size={12} />
            {note}
          </p>
        )}
        {ctx && view === 'app' && page!.apps.length === 0 && <Row setting="macAppsNone" label={t('hands.apps.none')} />}
        {ctx && (view === 'app' ? page!.apps.length > 0 : true) && (
          <ul className="ma-list" data-view={view}>
            {view === 'app'
              ? page!.apps.map((a) => <AppRow key={a.bundle_id} {...ctx} app={a} open={open.includes(a.bundle_id)} fold={() => fold(a.bundle_id)} />)
              : (team.bots ?? []).map((b) => <BotRow key={b.id} {...ctx} bot={b} show={show} />)}
          </ul>
        )}
        {ctx && view === 'bot' && !team.bots?.length && <Row setting="macAppsNoBots" label={t('hands.apps.noBots')} />}
      </div>
      <SavedSignIns core={core} t={t} />
    </Sec>
  );
}

/** The settings count for nothing now. What the file says is shown, so the owner confirms what they read. */
function SealRow({ t, page, team, change }: Ctx) {
  const [busy, setBusy] = useState(false);
  const confirm = (seen?: string) => (setBusy(true), void change({ kind: 'confirm', seen }).then(() => setBusy(false)));
  if (page.standing === 'unavailable')
    return (
      <div className="ma-seal" role="note" id={WHY} data-why={WHY} data-seal="unavailable">
        <b>{t('hands.apps.noSeal')}</b>
        <p>{t('hands.apps.noSealWhy')}</p>
      </div>
    );
  const says = claimLines(t, team, page.claim);
  return (
    <div className="ma-seal" role="alert" data-seal="confirm">
      <b>{t('hands.apps.confirm')}</b>
      <p id={WHY} data-why={WHY}>{t('hands.apps.confirmWhy')}</p>
      {says.length > 0 ? (
        <>
          <p>{t('hands.apps.fileSays')}</p>
          <ul>
            {says.map((line, i) => (
              <li key={`${i}:${line}`}>{line}</li>
            ))}
          </ul>
        </>
      ) : (
        <p>{t('hands.apps.fileEmpty')}</p>
      )}
      <div className="ma-acts">
        {says.length > 0 && (
          <button type="button" className="btn" data-ma="confirm" disabled={busy} aria-busy={busy} onClick={() => confirm(page.claim!.digest)}>
            {t('hands.apps.confirmUse')}
          </button>
        )}
        <button type="button" className="btn" data-ma="fresh" disabled={busy} aria-busy={busy} onClick={() => confirm()}>
          {t('hands.apps.confirmFresh')}
        </button>
      </div>
    </div>
  );
}

const claimLines = (t: T, team: Team, claim: Claim | null): string[] =>
  !claim
    ? []
    : [
        ...claim.profiles.map((p) => `${plain(p.app)}: ${t(FULL[p.profile])}`),
        ...claim.bots.map((b) => t('hands.apps.saysBot', { bot: botName(team, b.bot), app: plain(b.app) })),
        ...claim.rules.map((r) => t('hands.apps.saysRule', { name: plain(r.name), app: plain(r.app) })),
        ...claim.read_text.map((r) => t('hands.apps.saysText', { app: plain(r.app) })),
      ];

function Running({ core, t, add }: { core: CoreClient; t: T; add: (bundle: string) => void }) {
  const [apps, setApps] = useState<{ bundle_id: string; name: string }[] | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    let live = true;
    runningApps(core).then((a) => live && setApps(a), (e) => live && setError(rawError(e)));
    return () => void (live = false);
  }, [core]);
  return (
    <>
      <p>{apps && !apps.length ? t('hands.apps.allListed') : t('hands.apps.addWhat')}</p>
      <ErrorLine t={t} error={error} className="err" />
      {apps?.map((a) => <Item key={a.bundle_id} icon={<AppIcon core={core} bundle={a.bundle_id} size={20} />} label={plain(a.name)} run={() => add(a.bundle_id)} />)}
      <hr />
      <p>{t('hands.apps.never')}</p>
    </>
  );
}

/** A lease that runs now: who, how far, and the one press that ends it. */
function Live({ t, team, sessions, stop, app, inBot }: Ctx & { app: MacApp; inBot?: string }) {
  return (
    <>
      {app.leases
        .filter((l) => !inBot || l.bot === inBot)
        .map((l) => {
          const s = sessions.find((x) => x.id === l.session_id);
          const who = l.bot ? botName(team, l.bot) : s ? plain(sessionName(s)) : t('hands.apps.aChat');
          return (
            <div className="ma-live" key={l.lease_id} data-live={l.lease_id}>
              <i className="ma-dot" aria-hidden />
              <span>
                <b>{inBot ? t('hands.apps.workingIn', { app: plain(app.name) }) : t('hands.apps.working', { who })}</b>
                <em> · {t('hands.apps.steps', { n: Math.max(0, l.ops_total - l.ops_left), total: l.ops_total })}</em>
              </span>
              <button type="button" className="btn sm ma-stop" aria-label={t('hands.apps.stopIn', { who, app: plain(app.name) })} onClick={() => stop(app, l, who)}>
                <Icon name="square-fill" size={12} />
                {t('hands.apps.stop')}
              </button>
            </div>
          );
        })}
    </>
  );
}

function AppRow({ app, open, fold, ...ctx }: Ctx & { app: MacApp; open: boolean; fold: () => void }) {
  const { core, t, page, team, locked, change } = ctx;
  const name = plain(app.name);
  const bundle_id = app.bundle_id;
  const free = page.bots.filter((b) => b.hands && !app.bots.some((x) => x.bot === b.id));
  const drawer = `ma-d-${bundle_id}`;
  const words = app.rules.length ? t(app.rules.length === 1 ? 'hands.apps.button.one' : 'hands.apps.button.other', { n: app.rules.length }) : t('hands.apps.details');
  return (
    <li className="ma-row" data-app={bundle_id}>
      <div className="ma-l1">
        <AppIcon core={core} bundle={bundle_id} size={32} />
        <div className="ma-who">
          <h3>{name}</h3>
          {app.maker && <span>{plain(app.maker)}</span>}
        </div>
        <div className="ma-seg" title={app.web ? t('hands.apps.webCap') : undefined} aria-describedby={locked ? WHY : undefined}>
          <Seg name={`ma-profile-${bundle_id}`} label={t('hands.apps.profileOf', { app: name })} value={app.profile} options={PROFILES.map((p): [HandsProfile, ReactNode] => [p, t(PROFILE[p])])} disabled={locked} disabledOptions={app.web ? WEB_OFF : undefined} onChange={(profile) => void change({ kind: 'profile', bundle_id, profile })} />
        </div>
        <label className="ma-read">
          <Icon name="eye" size={12} />
          {t('hands.apps.read')}
          <Switch label={t('hands.apps.readOf', { app: name })} checked={app.read_text} disabled={locked} describedBy={locked ? WHY : undefined} onChange={(on) => void change({ kind: 'read_text', bundle_id, on })} />
        </label>
        <Pop className="btn q ma-more" end narrow label={t('hands.apps.more', { app: name })} mark={`more:${bundle_id}`} trigger={<Icon name="kebab-horizontal" size={16} />}>
          {(close) => (
            <>
              <Item label={t(open ? 'hands.apps.hide' : 'hands.apps.show')} run={() => (close(), fold())} />
              <Item danger label={t('hands.apps.removeApp')} run={() => (close(), ctx.removeApp(app))} />
            </>
          )}
        </Pop>
      </div>
      <div className="ma-l2">
        <div className="ma-chips">
          {app.bots.map((b) => {
            const who = botName(team, b.bot);
            return <StartChip key={b.bot} t={t} app={app} bot={b.bot} who={who} auto={b.auto} name={who} icon={<BotFace t={t} team={team} bot={botOf(team, b.bot)} size={20} />} change={(c) => void change(c)} onRemove={() => ctx.removeBot(app, b.bot, b.auto)} />;
          })}
          {!locked && (
            <Pop className="ma-chip add" label={t('hands.apps.addBotTo', { app: name })} mark={`add-bot:${bundle_id}`} trigger={<><Icon name="plus" size={12} />{t('hands.apps.addBot')}</>}>
              {(close) => (
                <>
                  <p>{t(free.length ? 'hands.apps.addBotWhat' : 'hands.apps.addBotNone')}</p>
                  {free.map((b) => <Item key={b.id} icon={<BotFace t={t} team={team} bot={botOf(team, b.id)} size={20} />} label={botName(team, b.id)} run={() => (close(), void change({ kind: 'bot', bundle_id, bot: b.id, start: 'ask' }))} />)}
                </>
              )}
            </Pop>
          )}
        </div>
        <button type="button" className="ma-fold" data-ma={`fold:${bundle_id}`} aria-label={`${words}, ${name}`} aria-expanded={open} aria-controls={drawer} onClick={fold}>
          {app.rules.length > 0 && <Icon name="star" size={12} />}
          {words}
          <Icon name="chevron-right" size={12} />
        </button>
      </div>
      <Live {...ctx} app={app} />
      <div className="ma-drawer" id={drawer} data-open={open || undefined}>
        <Well {...ctx} app={app} name={name} />
      </div>
    </li>
  );
}

function Well({ t, locked, change, removeApp, app, name }: Ctx & { app: MacApp; name: string }) {
  return (
    <div>
      <div className="ma-well">
        <b>
          {t(FULL[app.profile])}
          {app.profile === 'careful' && <small>{t('hands.apps.default')}</small>}
        </b>
        <div>
          <strong>{t(LIMIT[app.profile])}</strong> · {t(WHAT[app.profile])}
          {app.web && <p>{t('hands.apps.webCap')}</p>}
        </div>
        <b>{t('hands.apps.read')}</b>
        <div>{t(app.read_text ? 'hands.apps.readOn' : 'hands.apps.readOff')}</div>
        <b>{t('hands.apps.remembered')}</b>
        {app.rules.length ? (
          <ul className="ma-rules">
            {app.rules.map((r) => (
              <li key={r.id}>
                {plain(r.name)}
                <button type="button" aria-label={t('hands.apps.forget', { name: plain(r.name), app: name })} title={t('hands.apps.forget', { name: plain(r.name), app: name })} disabled={locked} onClick={() => void change({ kind: 'forget', rule_id: r.id })}>
                  <Icon name="x" size={12} />
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <div>{t('hands.apps.noRules')}</div>
        )}
        <div className="ma-tech">
          <code>{plain(app.bundle_id)}</code>
          <button type="button" className="btn q sm danger" aria-label={t('hands.apps.remove', { app: name })} onClick={() => removeApp(app)}>
            {t('hands.apps.removeApp')}
          </button>
        </div>
      </div>
    </div>
  );
}

function BotRow({ bot, show, ...ctx }: Ctx & { bot: Bot; show: (bundle: string) => void }) {
  const { core, t, page, team, locked, change } = ctx;
  const mine = page.apps.flatMap((a) => a.bots.filter((b) => b.bot === bot.id).map((b) => ({ app: a, auto: b.auto })));
  const free = page.apps.filter((a) => !mine.some((m) => m.app === a));
  const may = page.bots.some((b) => b.id === bot.id && b.hands);
  const autos = mine.filter((m) => m.auto).length;
  const name = plain(bot.name);
  const sum = [autos && t('hands.apps.nAuto', { n: autos }), mine.length - autos && t('hands.apps.nAsk', { n: mine.length - autos })].filter(Boolean).join(' · ');
  return (
    <li className="ma-row" data-bot={bot.id}>
      <div className="ma-l1">
        <BotFace t={t} team={team} bot={bot} size={32} />
        <div className="ma-who">
          <h3>{name}</h3>
          <span>{plain(bot.job.split('\n')[0] ?? '')}</span>
        </div>
        <span className="ma-sum">{sum}</span>
      </div>
      <div className="ma-l2">
        <div className="ma-chips">
          {mine.map(({ app, auto }) => (
            <StartChip key={app.bundle_id} t={t} app={app} bot={bot.id} who={name} auto={auto} name={plain(app.name)} more={t(PROFILE[app.profile])} icon={<AppIcon core={core} bundle={app.bundle_id} size={18} />} change={(c) => void change(c)} onRemove={() => ctx.removeBot(app, bot.id, auto)}>
              {(close) => <Item label={t('hands.apps.openApp', { app: plain(app.name) })} run={() => (close(), show(app.bundle_id))} />}
            </StartChip>
          ))}
          {!mine.length && <span className="ma-none">{t(may ? 'hands.apps.noApps' : 'hands.apps.botOff')}</span>}
          {may && !locked && free.length > 0 && (
            <Pop className="ma-chip add" label={t('hands.apps.addAppTo', { bot: name })} mark={`add-app:${bot.id}`} trigger={<><Icon name="plus" size={12} />{t('hands.apps.allowApp')}</>}>
              {(close) => (
                <>
                  <p>{t('hands.apps.addAppWhat')}</p>
                  {free.map((a) => <Item key={a.bundle_id} icon={<AppIcon core={core} bundle={a.bundle_id} size={20} />} label={plain(a.name)} run={() => (close(), void change({ kind: 'bot', bundle_id: a.bundle_id, bot: bot.id, start: 'ask' }))} />)}
                </>
              )}
            </Pop>
          )}
        </div>
      </div>
      {/* Every app: a yes on a card also lets it into one that has no setting for it. */}
      {page.apps.map((a) => <Live key={a.bundle_id} {...ctx} app={a} inBot={bot.id} />)}
    </li>
  );
}

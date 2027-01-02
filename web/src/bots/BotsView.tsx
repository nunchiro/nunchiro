// Ticket 1168 (owner 2026-11-26, mockup docs/design/bots-1166.html panels 1 and 2): the Bots view. Every bot on one screen,
// in two groups (in a seat, no seat); a press opens the bot's page: who it is (SOUL.md, read and edited here), its chat,
// its schedules, and "Models and limits", closed, holding the controls Settings > Team has today. Workers are not listed
// (1115: a worker is work). The words Light, Standard and Deep are not on this screen (994).
// Lane 1 of three: making a bot here (lane 2) and the handover card (lane 3) are not in it; "New bot" opens today's form.
import { useEffect, useRef, useState, type DragEvent, type FormEvent, type RefObject } from 'react';
import type { AcpRow, CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { isAllowedFaceImage, readDroppedImageFile, registerBotFaceDrop } from '../images/nativeDrop';
import { PLAIN } from '../plainText';
import { draftOf, LevelRule, LevelTable as LevelsTable, MatePicks, saveOp, UpTo, type Draft } from '../features/team';
import { openSeat, refreshTeam, setTeam, sitsHere, useTeam, type Team, type Teammate } from '../lead/lead';
import { isLevel, pairText, slotText, useLevels, type LevelTable } from '../lead/level';
import { openSchedules, ranOnce, useScheduleList, whenWords, type Schedule } from '../schedule/schedules';
import { openDigest } from '../digest/digest';
import { useRoom, type RoomMessage } from '../room/room';
import { basename } from '../tree';
import { withResumed, type Session } from '../types';
import { clean } from '../widgets/output';
import { askTemplates, eyesOf, LEVELS_FOLD, MEMORY_TAB, type Bot, type Eyes, type FaceSidecar, type TrackRecord } from './bots';
import { ChiefName } from './ChiefName';
import { ChiefTitleChip } from './ChiefRole';
import { useChiefTitle } from './chiefTitle';
import { Face } from './Face';
import { FaceCreator } from './FaceCreator';
import { uploadBotFace } from './faceRpc';
import { PageSummary } from '../settings/shell/PageActions';
import { CoreFeatureClient } from '../settings/useFeatureSetting';
import { BotDetails, BotRemove } from './BotDetails';
import { Advanced } from './Advanced';
import { BotMacApps } from './BotMacApps';
import { MemoryRows, MemoryTab } from './BotMemory';
import { familiesLine, sinceLine, TrackCard } from './TrackRecord';
import { BotPages } from '../pages/BotPages';
import './bots.css';

const agentWord = (bot: Bot) => (bot.agent === 'claude' ? 'Claude Code' : bot.agent === 'codex' ? 'Codex' : bot.agent.replace(/^acp:/, ''));
const seatWord = (t: T, bot: Bot, chief: string) => (bot.seat.kind === 'chief' ? chief : bot.seat.kind === 'lead' ? t('bots.seat.lead', { project: basename(bot.seat.project) }) : '');
/** "follows Claude Code", or "pinned: Opus · high" for a bot held to one model (its own, or a level's as the table has it now). */
function modelLine(t: T, table: LevelTable, bot: Bot, mate: Teammate | undefined) {
  if (bot.model.rule === 'pinned') return t('bots.model.pinned', { model: mate ? pairText(t, mate.kind, bot.model, { agent: mate.agent }) : bot.model.model });
  if (mate && isLevel(mate.level)) return t('bots.model.pinned', { model: slotText(t, table, mate, mate.level) });
  return t('bots.model.follows', { agent: agentWord(bot) });
}

/** Next upcoming scheduled run for a bot (moved from HomeParts.tsx AssistantRows). */
function nextRunLine(t: T, plans: readonly Schedule[], botId: string) {
  const next = plans.filter((p) => p.run.teammate === botId && p.next_ms > 0 && !p.paused && !p.pause_for_unknown && !ranOnce(p)).sort((a, b) => a.next_ms - b.next_ms)[0];
  return next ? t('home.mates.next', { when: new Date(next.next_ms).toLocaleString([], { weekday: 'short', hour: 'numeric', minute: '2-digit' }) }) : '';
}

/** Last non-team message this Home assistant wrote in Home's room (moved from HomeParts.tsx AssistantRows). */
function lastReportLine(messages: readonly RoomMessage[], sessions: Session[], botId: string) {
  const byId = withResumed(new Map(sessions.map((s) => [s.id, s])), sessions);
  const said = [...messages].reverse().find((x) => sitsHere(byId.get(x.from), botId) && x.kind !== 'team');
  return said ? (clean(said.body).split('\n').find((l) => l.trim()) ?? '') : '';
}

type Props = { core: CoreClient; t: T; sessions: Session[]; projects?: string[]; first?: string | null; /** Why the chat of `first` did not open. */ error?: unknown; open: (id: string) => void; onNew: () => void; /** Set in Settings > Bots: closes Settings. */ leave?: () => void };

export function BotsView({ core, t, sessions, projects = [], first, error, open, onNew, leave }: Props) {
  const team = useTeam(core, true);
  const { table, agents } = useLevels(core, true);
  const plans = useScheduleList() ?? [];
  const homeRoom = useRoom(core, team.home || null, true, false);
  const chief = useChiefTitle(t);
  const [shown, setShown] = useState<string | null>(first === LEVELS_FOLD ? null : (first?.replace(MEMORY_TAB, '') ?? null));
  const bots = team.bots ?? [];
  const mates = new Map(team.teammates.map((m) => [m.id, m]));
  const counted = Object.keys(team.records ?? {}).length > 0; // none: the core cannot read the tasks now
  const eyes = new Map(bots.map((b) => [b.id, eyesOf(sessions, b.id)]));
  const bot = bots.find((b) => b.id === shown);
  // A row and the back button unmount the control that had focus: the page's heading takes it, or the open bot's row on the
  // way back, so focus stays in the overlay. The view's first draw (a page opened by link) leaves focus to the overlay.
  const root = useRef<HTMLDivElement>(null);
  const was = useRef(shown);
  useEffect(() => {
    const from = was.current;
    was.current = shown;
    if (from === shown) return;
    const to = shown ? 'h2' : `.bot-row[data-bot="${CSS.escape(from!)}"]`;
    root.current?.querySelector<HTMLElement>(to)?.focus();
  }, [shown]);
  // The open bot removed (elsewhere) while its page shows: the list comes back without that row, so its first row (with no
  // bot left, New bot) takes the focus that went with the page. An async move takes only focus on nothing: focus the person
  // put elsewhere (the close button, the palette) stays there.
  const page = bot?.id ?? null;
  const had = useRef(page);
  useEffect(() => {
    const from = had.current;
    had.current = page;
    const lost = !document.activeElement || document.activeElement === document.body;
    if (from && !page && shown === from && lost) (root.current?.querySelector<HTMLElement>('.bot-row') ?? root.current?.querySelector<HTMLElement>('[data-bots-new]'))?.focus();
  }, [page, shown]);
  if (bot) return <BotPage key={bot.id} root={root} core={core} t={t} bot={bot} bots={bots} agents={agents} sidecar={team.faces?.[bot.id]} record={team.records?.[bot.id]} mate={mates.get(bot.id)} eyes={eyes.get(bot.id)!} table={table} line={modelLine(t, table, bot, mates.get(bot.id))} nextRun={nextRunLine(t, plans, bot.id)} lastReport={!mates.get(bot.id)?.project ? lastReportLine(homeRoom.messages, sessions, bot.id) : ''} projects={projects} home={team.home} sessions={sessions} back={() => setShown(null)} chat={() => openSeat(core, bot.id).then(({ session }) => open(session.id))} error={first === bot.id && error} openSession={open} leave={leave} memory={first === bot.id + MEMORY_TAB} />;
  const n = (e: Eyes) => bots.filter((b) => eyes.get(b.id) === e).length;
  const sum = [t(bots.length === 1 ? 'bots.count.one' : 'bots.count.other', { n: bots.length }), n('look') && t('bots.sum.look', { n: n('look') }), n('work') && t('bots.sum.work', { n: n('work') }), n('rest') && t('bots.sum.rest', { n: n('rest') })].filter((s) => !!s);
  const frame = leave ? 'bots-levels' : 'settings bots-levels'; // the Settings rows' look; Settings itself has it already
  const groups: [string, string, string, Bot[]][] = [
    ['seat', t('bots.group.seat'), t('bots.group.seatNote'), bots.filter((b) => b.seat.kind !== 'none')],
    ['none', t('bots.group.none'), t('bots.group.noneNote'), bots.filter((b) => b.seat.kind === 'none')],
  ];
  return (
    <div className="botsv" data-bots ref={root}>
      <div className="botsv-in">
        <div className="bots-top">
          {leave ? <PageSummary parts={sum.map((s) => ['', s])} /> : <span className="dim" data-bots-sum>{sum.join(' · ')}</span>}
          <span className="sp" />
          <button type="button" className="btn q" data-open-digest onClick={() => openDigest()}>{t('digest.title')}</button>
          <button type="button" className="btn" data-bots-templates onClick={() => askTemplates()}>{t('templates.open')}</button>
          <button type="button" className="btn withicon" data-bots-new onClick={onNew}>
            <Icon name="plus" size={14} />
            {t('bots.new')}
          </button>
        </div>
        {bots.length === 0 && (
          <div className="bots-none">
            <p>{t('bots.empty')}</p>
            <button type="button" className="btn" onClick={() => askTemplates()}>{t('templates.browse')}</button>
            <button type="button" className="btn p" onClick={onNew}>{t('bots.new')}</button>
          </div>
        )}
        {groups.map(
          ([key, title, note, list]) =>
            list.length > 0 && (
              <section className="bots-g" key={key} data-bots-group={key} aria-label={title}>
                <header>
                  {title} <small>{note}</small>
                </header>
                <div className="bots-list">
                  {list.map((b) => {
                    const nextRun = nextRunLine(t, plans, b.id);
                    const report = !mates.get(b.id)?.project ? lastReportLine(homeRoom.messages, sessions, b.id) : '';
                    return (
                      <button type="button" className="bot-row" key={b.id} data-bot={b.id} onClick={() => setShown(b.id)}>
                        <Face t={t} face={b.face} name={b.name} eyes={eyes.get(b.id)!} botId={b.id} sidecar={team.faces?.[b.id]} />
                        <span>
                          <b className="bot-name">
                            <span className="wordcut">{b.name}</span>
                            {b.seat.kind !== 'none' && <i className="bot-seat" data-seat={b.seat.kind}>{seatWord(t, b, chief)}</i>}
                          </b>
                          <span className="dim wordcut" data-bot-since>
                            {counted && sinceLine(t, team.records?.[b.id])}
                          </span>
                          {report && (
                            <span className="dim wordcut" data-bot-report title={report}>
                              {report}
                            </span>
                          )}
                        </span>
                        <span>
                          <span className="bot-now" data-eyes={eyes.get(b.id)}>
                            {t(`bots.now.${eyes.get(b.id)!}`)}
                          </span>
                          {nextRun && (
                            <span className="dim wordcut" data-bot-next>
                              {nextRun}
                            </span>
                          )}
                        </span>
                        <span>
                          <span className="dim wordcut" data-bot-model>
                            {modelLine(t, table, b, mates.get(b.id))}
                          </span>
                        </span>
                      </button>
                    );
                  })}
                </div>
              </section>
            ),
        )}
        {/* Closed until asked for, as a bot's own fold: the level table applies to every bot. */}
        <details className="bot-card bot-models" data-bots-levels open={first === LEVELS_FOLD || undefined}>
          <summary>
            <Icon name="chevron-right" size={12} />
            {t('bots.models')} <small>{t('bots.levels.note')}</small>
          </summary>
          {/* The Settings rows, drawn as Settings draws them (bots.css: the frame's own layout is dropped here). */}
          <div className={frame} role="region" aria-label={t('bots.models')}>
            <div className="sbody">
              <CoreFeatureClient.Provider value={core}>
                <LevelsTable t={t} core={core} agents={agents} />
              </CoreFeatureClient.Provider>
            </div>
          </div>
        </details>
        {/* Memory for every bot, beside Models and limits; a bot's own memory is on its page's Memory tab. */}
        <details className="bot-card bot-models" data-bots-memory>
          <summary>
            <Icon name="chevron-right" size={12} />
            {t('memory.settings')}
          </summary>
          <div className={frame} role="region" aria-label={t('memory.settings')}>
            <div className="sbody">
              <CoreFeatureClient.Provider value={core}>
                <MemoryRows t={t} core={core} />
              </CoreFeatureClient.Provider>
            </div>
          </div>
        </details>
      </div>
    </div>
  );
}

function BotPage({ root, core, t, bot, bots, agents, sidecar, record, mate, eyes, table, line, nextRun, lastReport, projects, home, sessions, back, chat, error, openSession, leave, memory }: { root: RefObject<HTMLDivElement | null>; core: CoreClient; t: T; bot: Bot; bots: Bot[]; agents: AcpRow[]; sidecar?: FaceSidecar; record?: TrackRecord; mate?: Teammate; eyes: Eyes; table: LevelTable; line: string; nextRun: string; lastReport: string; projects: string[]; home?: string; sessions: Session[]; back: () => void; chat: () => Promise<void>; error?: unknown; openSession: (id: string) => void; leave?: () => void; memory?: boolean }) {
  const schedules = (useScheduleList() ?? []).filter((s) => s.run.teammate === bot.id);
  const [tab, setTab] = useState<'profile' | 'memory'>(memory ? 'memory' : 'profile');
  const [faceErr, setFaceErr] = useState('');
  const [refused, setRefused] = useState(error);
  const [faceBusy, setFaceBusy] = useState(false);
  const [studioOpen, setStudioOpen] = useState(false);
  const [faceDrag, setFaceDrag] = useState(false);
  const faceInput = useRef<HTMLInputElement>(null);
  const pinned = line !== t('bots.model.follows', { agent: agentWord(bot) });
  const chief = useChiefTitle(t);
  const seat = bot.seat.kind !== 'none' && <i className="bot-seat" data-seat={bot.seat.kind}>{seatWord(t, bot, chief)}</i>;
  const uploadFaceRef = useRef<(file: File | undefined) => Promise<void>>(async () => {});
  const uploadFace = async (file: File | undefined) => {
    if (!file || faceBusy) return;
    setFaceErr('');
    setFaceBusy(true);
    try {
      await uploadBotFace(core, bot.id, file);
      await refreshTeam(core);
    } catch (e) {
      setFaceErr(rawError(e));
    } finally {
      setFaceBusy(false);
    }
  };
  uploadFaceRef.current = uploadFace;
  useEffect(() => {
    return registerBotFaceDrop((paths) => {
      const path = paths[0];
      if (!path) return;
      void readDroppedImageFile(path)
        .then((file) => uploadFaceRef.current(file))
        .catch((e) => setFaceErr(rawError(e)));
    });
  }, [bot.id]);
  const onFaceDragOver = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    if (!faceDrag) setFaceDrag(true);
  };
  const onFaceDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
    setFaceDrag(false);
  };
  const onFaceDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setFaceDrag(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    if (!isAllowedFaceImage(file)) {
      setFaceErr(t('bots.face.wrongType'));
      return;
    }
    void uploadFace(file);
  };
  const creatorProject = mate?.project ?? home ?? projects[0] ?? '';
  const clearFace = async () => {
    if (faceBusy) return;
    setFaceErr('');
    setFaceBusy(true);
    try {
      await core.request({ op: 'bot_face_clear', id: bot.id });
      await refreshTeam(core);
    } catch (e) {
      setFaceErr(rawError(e));
    } finally {
      setFaceBusy(false);
    }
  };
  return (
    <div className="botsv" data-bots data-bot-page={bot.id} ref={root}>
      <div className="botsv-in">
        <button type="button" className="bot-back" onClick={back}>
          ← {t('bots.back')}
        </button>
        <div className="bot-head">
          <div
            className="bot-face-ctl"
            data-bot-face-drop
            data-drop-active={faceDrag || undefined}
            onDragOver={onFaceDragOver}
            onDragLeave={onFaceDragLeave}
            onDrop={onFaceDrop}
          >
            <Face t={t} face={bot.face} name={bot.name} eyes={eyes} size={56} botId={bot.id} sidecar={sidecar} />
            <input ref={faceInput} type="file" hidden accept="image/png,image/jpeg,image/webp,image/heic,image/heif" aria-label={t('bots.face.upload')} onChange={(e) => (void uploadFace(e.target.files?.[0]), (e.target.value = ''))} />
            <div className="bot-face-acts">
              <button type="button" className="btn" data-bot-face-upload disabled={faceBusy} aria-busy={faceBusy || undefined} onClick={() => faceInput.current?.click()}>
                {t('bots.face.upload')}
              </button>
              <button type="button" className="btn" data-bot-face-create aria-expanded={studioOpen} onClick={() => setStudioOpen((v) => !v)}>
                {t('bots.face.create')}
              </button>
              {sidecar && (
                <button type="button" className="btn" data-bot-face-reset disabled={faceBusy} aria-busy={faceBusy || undefined} onClick={() => void clearFace()}>
                  {t('bots.face.reset')}
                </button>
              )}
            </div>
            <ErrorLine t={t} error={faceErr} className="dim" />
          </div>
          <div>
            {bot.seat.kind === 'chief' && mate ? (
              <ChiefName core={core} t={t} lead={mate}><ChiefTitleChip t={t} /></ChiefName>
            ) : (
              <h2 tabIndex={-1}>
                <span className="wordcut">{bot.name}</span>
                {seat}
              </h2>
            )}
            <p data-bot-since>{record && sinceLine(t, record)}</p>
            <span className="dim">{[pinned ? `${agentWord(bot)} · ${line}` : line, familiesLine(t, record)].filter(Boolean).join(' · ')}</span>
            {lastReport && <p className="dim" data-bot-report>{lastReport}</p>}
            <ErrorLine t={t} error={refused} className="conflict errline" />
          </div>
          <button type="button" className="btn p" data-bot-chat onClick={() => void chat().catch(setRefused)}>
            {t('bots.openChat')}
          </button>
        </div>
        {studioOpen && (
          <FaceCreator
            core={core}
            t={t}
            bot={bot}
            job={mate?.job}
            bots={bots}
            agents={agents}
            project={creatorProject}
            busy={faceBusy}
            onPickFile={() => faceInput.current?.click()}
            onUploadFile={uploadFace}
            onOpenSession={(id) => {
              setStudioOpen(false);
              openSession(id);
            }}
            onClose={() => setStudioOpen(false)}
          />
        )}
        {/* The page's first tabs: Profile is who the bot is and how it runs; Memory is what it keeps (mockup frame 1). */}
        <div className="bot-tabs" role="tablist" aria-label={t('memory.tabs', { name: bot.name })}>
          {(['profile', 'memory'] as const).map((k) => (
            <button type="button" role="tab" key={k} aria-selected={tab === k} tabIndex={tab === k ? 0 : -1} data-bot-tab={k} onClick={() => setTab(k)}
              onKeyDown={(e) => {
                if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
                e.preventDefault();
                const next = k === 'profile' ? 'memory' : 'profile';
                setTab(next);
                e.currentTarget.parentElement?.querySelector<HTMLButtonElement>(`[data-bot-tab="${next}"]`)?.focus();
              }}
            >
              {t(k === 'profile' ? 'memory.tab.profile' : 'memory.tab.memory')}
            </button>
          ))}
        </div>
        {tab === 'memory' ? (
          <MemoryTab core={core} t={t} bot={bot} />
        ) : (
          <>
            {record && <TrackCard t={t} record={record} />}
            {mate && <BotDetails core={core} t={t} bot={bot} mate={mate} projects={projects} home={home} />}
            <Soul core={core} t={t} bot={bot} />
            <BotMacApps core={core} t={t} bot={bot} key={`mac-${bot.id}`} />
            <section className="bot-card" aria-label={t('bots.schedules')}>
              <header>
                {t('bots.schedules')}
                {nextRun && <small data-bot-next>{nextRun}</small>}
                <span className="sp" />
                <button type="button" className="btn" onClick={() => (leave?.(), openSchedules())}>
                  {t('bots.schedules.open')}
                </button>
              </header>
              {schedules.length === 0 && <span className="bot-sched dim">{t('bots.schedules.none')}</span>}
              {schedules.map((s) => (
                <button type="button" className="bot-sched" key={s.id} data-bot-schedule={s.id} onClick={() => (leave?.(), openSchedules(s.id))}>
                  <span className="wordcut">{(s.run.task ?? '').split('\n')[0]}</span>
                  <span className="dim">
                    {whenWords(t, s)}
                    {s.paused ? ` · ${t('bots.schedules.paused')}` : s.pause_for_unknown ? ` · ${t('schedule.result.held')}` : ''}
                  </span>
                </button>
              ))}
            </section>
            <BotPages core={core} t={t} bot={bot.id} />
            {/* Closed until asked for (owner: model handles stay off the default screen). The key reopens it closed per bot. */}
            <details className="bot-card bot-models" data-bot-models key={bot.id}>
              <summary>
                <Icon name="chevron-right" size={12} />
                {t('bots.models')} <small>{pinned ? t('bots.models.pinned', { model: line.replace(/^[^:]*:\s*/, '') }) : t('bots.models.follow')}</small>
              </summary>
              {mate && (
                <div className="settings bots-levels" role="region" aria-label={t('bots.models')}>
                  <Models core={core} t={t} mate={mate} table={table} />
                </div>
              )}
            </details>
            {mate && <Advanced key={mate.id} core={core} t={t} mate={mate} />}
            {mate && <BotRemove core={core} t={t} mate={mate} sessions={sessions} schedules={schedules} onRemoved={back} />}
          </>
        )}
      </div>
    </div>
  );
}

/** Who the bot is: its SOUL.md, shown as it is; Edit changes the file itself (the core keeps it beside the bot's memory). */
function Soul({ core, t, bot }: { core: CoreClient; t: T; bot: Bot }) {
  const [text, setText] = useState<string | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<unknown>('');
  const ask = (text?: string) =>
    core.request({ op: 'bot_soul', id: bot.id, ...(text === undefined ? {} : { text }) }).then(
      (r) => (setText((r as { text: string }).text), setDraft(null), setError(''), true),
      (e) => (setError(e), false),
    );
  useEffect(() => void ask(), [core, bot.id]); // eslint-disable-line react-hooks/exhaustive-deps
  // Save and Cancel unmount the form that had focus: Edit, back in its place, takes it. A failed save keeps the form and its focus.
  // Only focus that went with the form (now on the body) moves: a person who went elsewhere while a save ran stays there.
  const edit = useRef<HTMLButtonElement>(null);
  const closing = useRef(false);
  const save = (e: FormEvent) => (e.preventDefault(), (closing.current = true), void ask(draft ?? '').then((ok) => ok || (closing.current = false)));
  useEffect(() => void (draft === null && closing.current && ((closing.current = false), (!document.activeElement || document.activeElement === document.body) && edit.current?.focus())), [draft]);
  return (
    <section className="bot-card" data-bot-soul aria-label={t('bots.soul')}>
      <header>
        {t('bots.soul')} <small>{t('bots.soul.who', { name: bot.name })}</small>
        <span className="sp" />
        {draft === null && text !== null && (
          <button type="button" className="btn" data-soul-edit ref={edit} onClick={() => setDraft(text)}>
            {t('bots.soul.edit')}
          </button>
        )}
      </header>
      <ErrorLine t={t} error={error ? rawError(error) : ''} />
      {draft === null ? (
        <pre className="bot-soul">{text}</pre>
      ) : (
        <form onSubmit={save}>
          <textarea {...PLAIN} className="sinp" aria-label={t('bots.soul.label', { name: bot.name })} value={draft} autoFocus onChange={(e) => setDraft(e.target.value)} />
          <div className="bot-acts">
            <button type="submit" className="btn" disabled={!draft.trim()}>
              {t('bots.soul.save')}
            </button>
            <button type="button" className="btn" onClick={() => ((closing.current = true), setDraft(null), setError(''))}>
              {t('bots.soul.cancel')}
            </button>
          </div>
        </form>
      )}
    </section>
  );
}

/** Today's model controls for one bot, as Settings > Team has them: the agent, the level rule, Auto's limit and a custom
 *  model. Saved through the same `team_save`, so the core's rules are the same ones. */
function Models({ core, t, mate, table }: { core: CoreClient; t: T; mate: Teammate; table: LevelTable }) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(mate));
  const [error, setError] = useState<unknown>('');
  const [busy, setBusy] = useState(false);
  const saved = JSON.stringify(draftOf(mate));
  useEffect(() => {
    setDraft(draftOf(mate));
  }, [saved]); // eslint-disable-line react-hooks/exhaustive-deps
  const dirty = JSON.stringify(draft) !== saved;
  const save = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    try {
      const got = (await core.request(saveOp(draft))) as Team;
      setTeam(got);
      const now = got.teammates.find((m) => m.id === mate.id);
      if (now) setDraft(draftOf(now));
      setError('');
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };
  return (
    <form onSubmit={(e) => void save(e)}>
      <div className="team-picks">
        <MatePicks t={t} core={core} draft={draft} setDraft={setDraft} part="agent" />
      </div>
      <LevelRule t={t} table={table} draft={draft} setDraft={setDraft} />
      <UpTo t={t} table={table} draft={draft} setDraft={setDraft} />
      <div className="team-picks" role="group" aria-label={t('level.custom')}>
        <MatePicks t={t} core={core} draft={draft} setDraft={setDraft} part="model" />
      </div>
      <ErrorLine t={t} error={error ? rawError(error) : ''} />
      <div className="bot-acts">
        <button type="submit" className="btn" disabled={busy || !dirty} aria-busy={busy || undefined}>
          {t('bots.models.save')}
        </button>
      </div>
    </form>
  );
}

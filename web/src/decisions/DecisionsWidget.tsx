// V2-8e (DECISIONW): the "Decisions" widget lists every session's pending decisions, oldest first, grouped by session.
// Each group is the existing DecisionCard, hosted (chat/DecisionCard.tsx owns the answer, risky and focus rules). The
// widget header is the sidebar's (NODUP): this body only counts.
import { TriggerProposalCard } from '../schedule/TriggerProposalCard';
import { Fragment, useEffect, useRef, useState, type ReactElement } from 'react';
import { accountName } from '../api';
import { DecisionCard } from '../chat/DecisionCard';
import { plain } from '../chat/pending';
import type { Key } from '../i18n';
import { dayWords } from '../schedule/schedules';
import { whoOf, type Answer } from '../queue/answer';
import { asks, isUnknownOwnerAsk, waitingItems } from '../tree/decisions';
import { tEn, type OnAnswer, type T } from '../tree/DecisionLine';
import { age, basename } from '../tree';
import { withResumed, type Decision, type Session } from '../types';
import './decisions.css';
import { ErrorLine, rawError } from '../errors';
import { NightTidyCard } from '../bots/NightTidyCard';
import type { CoreClient } from '../api';
import { LessonWeeks } from '../notes/LessonsCard';
import { MergeCard } from '../notes/MergeCard';
import { coordinates } from '../lead/coordinator';
import { useTeamNow } from '../lead/lead';
import { leadName } from '../tree/leadName';
import { useWeeks } from '../notes/weeks';
import { DesignAsk } from '../projectnotes/NotesCards'; // lead structure F5
import { answerLines, ReplyAsk } from '../ask/ReplyAsk';
import { takesWords, useAsks } from '../ask/asks';
import { BotOfferCard } from '../bots/BotOfferCard';
import { FaceOfferCard } from '../bots/FaceOfferCard';
import { InstallCard } from './InstallCard';
import { GoalCard } from '../lead/GoalCard';
import { OutboxCard } from '../lead/OutboxCard';
import { ScheduleCard } from '../schedule/ScheduleCard';
import { ProposalCard } from '../lead/ProposalCard';
import { DigestCards } from '../digest/DigestView';
import { PermissionSheet } from '../approval/PermissionSheet';
import { LibraryCard } from './LibraryCard';
import { SkillDiffCard } from './SkillDiffCard';
import { HandsLeaseCard, isHandsLease } from '../hands/LeaseCard';
import { FillCard, isFill } from '../hands/FillCard';
import { isSignIn, SignInCard } from '../hands/SignInCard';
import { AfterReading, HandoffCard, LeaseCard, StepCard } from './StepCard';
import { UnknownOwnerCard } from './UnknownOwnerCard';

/** A jump from a decision row: the session to show first, and a number that changes with each jump. */
export interface Ask {
  to: string;
  n: number;
}

interface Props {
  sessions: Session[];
  onAnswer: OnAnswer;
  /** The focus request of a jump, until it is used once. */
  ask: Ask | null;
  onBack: () => void;
  onFocused: () => void;
  onAnswered: () => void;
  /** V2-14f: the window's catalogue lookup; English when the caller passes none. */
  t?: T;
  /** Needs 225: the snapshot's owner items; the widget shows the agents' Codex reset asks among them. */
  owner?: Decision[];
  /** Ticket 990 slice h: the merge card keeps its lessons as notes before the yes. */
  core: CoreClient;
  /** The Home folder: a teammate seat elsewhere names its project on its card (every project's lead is "Lead"). */
  home?: string;
  /** Ticket 1030: the session in front; what it still lists here is also on the card above its composer. */
  front?: string | null;
  /** The one project the widget is about (`scopeToPlace`); none: all. */
  place?: string;
}

const oldest = (s: Session) => Math.min(...asks(s.pending).map((d) => d.observed_at));

/** In a zone the widget may sit on a hidden tab: show it, as the jump asks to see this widget where it is. */
function reveal(el: HTMLElement | null) {
  const wg = el?.closest<HTMLElement>('.wg');
  if (!wg?.hidden) return;
  const i = [...(wg.parentElement?.querySelectorAll(':scope > .wg') ?? [])].indexOf(wg);
  wg.parentElement?.querySelectorAll<HTMLElement>('[role="tab"]')[i]?.click();
}

/** Needs 225: an agent's ask to use one Codex reset ticket (an owner item, answered in this window only). Allow spends
 *  one through the owner's own codex; Deny spends nothing. Both are logged on the Usage page. */
function ResetCard({ d, sessions, onAnswer, t }: { d: Decision; sessions: Session[]; onAnswer: OnAnswer; t: T }) {
  const [err, setErr] = useState('');
  const [done, setDone] = useState(false);
  if (d.owner?.type !== 'codex_reset') return null;
  const s = sessions.find((x) => x.id === d.session_id);
  const who = plain(s ? whoOf(s) : t('decisions.someSession'));
  const label = t('usage.reset.cardAsk', { who, account: plain(accountName(t, { default: d.owner.folder === null, label: d.owner.account })) });
  const send = (a: Answer) => {
    const p = onAnswer(d, a);
    if (!p) return;
    setDone(true);
    p.then(
      () => {},
      (e: Error) => (setErr(rawError(e)), setDone(false)),
    );
  };
  return (
    <div className="deccard hosted" role="group" aria-label={label}>
      <div className="dwh">
        <b>{who}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <div className="dc-item" data-item={d.id}>
        <p className="dc-what">{label}</p>
        {d.owner.reason && <p className="dc-why">{plain(d.owner.reason)}</p>}
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button type="button" className="b y" data-act="allow" disabled={done} onClick={() => send({ type: 'allow_once' })}>
            {t('decisions.allow')}
          </button>
          <button type="button" className="b d" data-act="deny" disabled={done} onClick={() => send({ type: 'deny' })}>
            {t('decisions.deny')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** One-time migration card for existing installs: Yes seals agent browsers and closes shared agent views; No keeps built-in. */
function SealAgentBrowserCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const [err, setErr] = useState('');
  const [done, setDone] = useState(false);
  if (d.owner?.type !== 'seal_agent_browser') return null;
  const title = t('bprofiles.sealCardTitle');
  const send = (answer: Answer) => {
    const p = onAnswer(d, answer);
    if (!p) return;
    setDone(true);
    p.then(
      () => {},
      (e: Error) => (setErr(rawError(e)), setDone(false)),
    );
  };
  return (
    <div className="deccard hosted" role="group" aria-label={title} data-item={d.id} data-seal-agent-browser>
      <div className="dc-item">
        <p className="dc-what">{title}</p>
        <p className="dc-why">{t('bprofiles.sealCardWhy')}</p>
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button type="button" className="b y" data-act="seal-agent-browser" disabled={done} onClick={() => send({ type: 'allow_once' })}>
            {t('bprofiles.sealCardYes')}
          </button>
          <button type="button" className="b" data-act="keep-shared-browser" disabled={done} onClick={() => send({ type: 'deny' })}>
            {t('bprofiles.sealCardNo')}
          </button>
        </div>
      </div>
    </div>
  );
}

/** A repo setup script that waits for approval: a quiet card (no dot, not counted), whose Review opens the setup sheet.
 *  The sheet reads the script from the worktree and approves exactly what it shows. */
function SetupCard({ d, core, onAnswer, t }: { d: Decision; core: CoreClient; onAnswer: OnAnswer; t: T }) {
  const [open, setOpen] = useState(false);
  const [done, setDone] = useState(false);
  const [err, setErr] = useState('');
  if (d.owner?.type !== 'setup') return null;
  // Not now drops the ask (the setup does not run); an ask whose worktree went outside Nunchiro has no other way out.
  const dismiss = () => {
    const p = onAnswer(d, { type: 'deny' });
    if (!p) return;
    setDone(true);
    p.then(
      () => {},
      (e: Error) => (setErr(rawError(e)), setDone(false)),
    );
  };
  const { path } = d.owner;
  const title = t('setupSheet.title', { name: plain(basename(path)) });
  return (
    <div className="deccard hosted" role="group" aria-label={title} data-item={d.id} data-setup={path}>
      <div className="dwh">
        <b>{t('field.setupScript')}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <div className="dc-item">
        <p className="dc-what" title={path}>
          {title}
        </p>
        <p className="dc-why">{t('setupSheet.kind')}</p>
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button type="button" className="b" data-act="review" disabled={done} onClick={() => setOpen(true)}>
            {t('rest.shell.strip.review')}
          </button>
          <button type="button" className="b" data-act="not-now" disabled={done} onClick={dismiss}>
            {t('lead.roleCard.notNow')}
          </button>
        </div>
      </div>
      {open && <PermissionSheet core={core} t={t} name={path} subject="setup" onClose={() => setOpen(false)} />}
    </div>
  );
}

/** A project lead's machine policy proposal (`nunchiro machines propose`): shows the validated summary and reason
 *  apart, and applies the patch only when the owner clicks Allow (confirmed = true). */
function MachinePolicyCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const [err, setErr] = useState('');
  const [done, setDone] = useState(false);
  if (d.owner?.type !== 'machine_policy') return null;
  const { from, summary, reason } = d.owner;
  const who = plain(from);
  const what = plain(summary);
  const send = (yes: boolean) => {
    const p = onAnswer(d, { type: yes ? 'allow_once' : 'deny' }, yes);
    if (!p) return;
    setDone(true);
    p.then(
      () => {},
      (e: Error) => (setErr(rawError(e)), setDone(false)),
    );
  };
  return (
    <div className="deccard hosted" role="group" aria-label={what} data-item={d.id} data-machine-policy>
      <div className="dwh">
        <b>{who}</b>
        <span className="tm">{age(t, Date.now() - d.observed_at)}</span>
      </div>
      <div className="dc-item">
        <p className="dc-what">{what}</p>
        {reason && <p className="dc-why">{plain(reason)}</p>}
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button type="button" className="b y" data-act="allow" disabled={done} onClick={() => send(true)}>
            {t('decisions.allow')}
          </button>
          <button type="button" className="b d" data-act="deny" disabled={done} onClick={() => send(false)}>
            {t('decisions.deny')}
          </button>
        </div>
      </div>
    </div>
  );
}

const UNKNOWN_OPS: Record<string, Key> = {
  calendar_create: 'outbox.unknown.calendarCreate',
  calendar_move: 'outbox.unknown.calendarMove',
  reminder_add: 'outbox.unknown.reminderAdd',
  reminder_complete: 'outbox.unknown.reminderComplete',
  shortcut_run: 'outbox.unknown.shortcutRun',
};
/** An outward action whose result Nunchiro never saw (a crash or a timeout in the middle). Both buttons settle it, as
 *  `nunchiro life reconcile` does; until then its target waits. */
function UnknownResultCard({ d, onAnswer, t }: { d: Decision; onAnswer: OnAnswer; t: T }) {
  const [err, setErr] = useState('');
  const [done, setDone] = useState(false);
  if (d.owner?.type !== 'effect_unknown') return null;
  const { op, target, at } = d.owner;
  const what = t('outbox.unknown.title', { action: Object.hasOwn(UNKNOWN_OPS, op) ? t(UNKNOWN_OPS[op]) : plain(op) });
  const send = (happened: boolean) => {
    const p = onAnswer(d, { type: happened ? 'allow_once' : 'deny' }, true);
    if (!p) return;
    setDone(true);
    p.then(
      () => {},
      (e: Error) => (setErr(rawError(e)), setDone(false)),
    );
  };
  return (
    <div className="deccard hosted" role="group" aria-label={what} data-item={d.id} data-unknown-result>
      <div className="dwh">
        <b>{t('outbox.card.kindHelper')}</b>
        <span className="tm">{dayWords(t, at)}</span>
      </div>
      <div className="dc-item">
        <p className="dc-what">{what}</p>
        <p className="dc-why" data-target>
          {t('outbox.effect.target')}: {plain(target)}
        </p>
        <p className="dc-why">{t('outbox.unknown.why')}</p>
        <ErrorLine t={t} error={err} className="dc-hint err" />
        <div className="dc-btns">
          <button type="button" className="b" data-act="happened" disabled={done} onClick={() => send(true)}>
            {t('outbox.unknown.yes')}
          </button>
          <button type="button" className="b" data-act="not-happened" disabled={done} onClick={() => send(false)}>
            {t('outbox.unknown.no')}
          </button>
        </div>
      </div>
    </div>
  );
}

export function DecisionsWidget({ sessions, onAnswer, ask, onBack, onFocused, onAnswered, t = tEn, owner = [], core, home, front, place }: Props) {
  const team = useTeamNow();
  const root = useRef<HTMLDivElement>(null);
  const finished = useWeeks().some((w) => !place || w.project === place); // a week that waits is in `count`
  const projected = useAsks();
  // A jump is used up whatever happens: the card of its session (if one is on screen) moves focus in its own timer,
  // which runs first (a child's effects run before its parent's); a session with nothing waiting has no card, and an
  // unused ask would send the session's next prompt's focus onto its Allow.
  useEffect(() => {
    if (!ask) return;
    reveal(root.current);
    const t = setTimeout(onFocused, 0);
    return () => clearTimeout(t);
  }, [ask?.n]); // eslint-disable-line react-hooks/exhaustive-deps
  const waiting = sessions.filter((s) => asks(s.pending).length).sort((a, b) => oldest(a) - oldest(b));
  const nights = owner.filter((d) => d.owner?.type === 'night_tidy');
  const skillDiffs = owner.filter((d) => d.owner?.type === 'skill_diff');
  const resets = owner.filter((d) => d.owner?.type === 'codex_reset');
  const sealBrowser = owner.filter((d) => d.owner?.type === 'seal_agent_browser');
  const merges = owner.filter((d) => d.owner?.type === 'merge');
  const byId = withResumed(new Map(sessions.map((s) => [s.id, s])), sessions); // a merge card filed before its lead's Resume
  const offers = owner.filter((d) => d.owner?.type === 'bot');
  const faceOffers = owner.filter((d) => d.owner?.type === 'face_offer');
  const installs = owner.filter((d) => d.owner?.type === 'install');
  // A question answered by a reply (an item question), as the core projected it; only the owner items shown here.
  const replies = projected.filter((v) => takesWords(v) && owner.some((d) => d.id === v.id));
  const proposed = owner.filter((d) => d.owner?.type === 'trigger');
  const goals = owner.filter((d) => d.owner?.type === 'goal');
  const schedules = owner.filter((d) => d.owner?.type === 'schedule' && d.owner.change !== 'failed'); // failed schedules are Receipts in Digest
  const outbox = owner.filter((d) => d.owner?.type === 'outward'); // ticket 1002 lane 2
  const proposals = owner.filter((d) => d.owner?.type === 'session_close' || d.owner?.type === 'playbook' || d.owner?.type === 'goal_end'); // ticket 1113; the playbook card
  const setups = owner.filter((d) => d.owner?.type === 'setup');
  const steps = owner.filter((d) => d.owner?.type === 'step' || d.owner?.type === 'lease' || d.owner?.type === 'handoff' || isSignIn(d) || isFill(d));
  const machinePolicies = owner.filter((d) => d.owner?.type === 'machine_policy');
  const unknownResults = owner.filter((d) => d.owner?.type === 'effect_unknown');
  const unknownAsks = owner.filter(isUnknownOwnerAsk);
  const items = waitingItems(sessions, owner);
  const count = items.length;
  const remote = items.map(item => item.d).filter(d => d.peer);
  const answers = answerLines(t, projected.filter((v) => !place || v.who.place === place));
  // Every owner card says what its session read from outside first ("after reading: web").
  const read = (d: Decision, card: ReactElement) => (
    <Fragment key={d.id}>
      <AfterReading d={d} t={t} />
      {card}
    </Fragment>
  );
  return (
    <div ref={root} className="dw" data-widget-body="decisions">
      {core && <DigestCards core={core} t={t} />}
      {answers}
      {count === 0 && !setups.length && !finished ? (
        !answers.length && <p className="dw-empty">{t('decisions.none')}</p>
      ) : (
        <>
          {count > 0 && <p className="dw-count">{t('decisions.waiting', { count })}</p>}
          {remote.map(d => d.peer && (
            <div key={d.id} className="peer-decision" data-item={d.id} data-peer-decision={d.peer.machine} data-offline={d.peer.offline || undefined}>
              <span>{plain(d.text)}</span>
              <span className="dim">{t('decisions.answerOn', { machine: d.peer.machine })}</span>
              {d.peer.offline && <span className="dim">{t('decisions.offline')}</span>}
            </div>
          ))}
          {merges.map((d) => {
            const s = byId.get(d.session_id);
            const who = s && (s.project_lead || coordinates(team, sessions, s) ? leadName(s, team) : whoOf(s));
            return read(d, <MergeCard d={d} core={core} onAnswer={onAnswer} t={t} who={who} />);
          })}
          {offers.map((d) =>
            read(
              d,
              <BotOfferCard d={d} home={home} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {faceOffers.map((d) =>
            read(
              d,
              <FaceOfferCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {installs.map((d) =>
            read(
              d,
              <InstallCard d={d} core={core} home={home} onAnswer={onAnswer} onAnswered={onAnswered} t={t} />,
            ),
          )}
          {proposed.map((d) =>
            read(
              d,
              <TriggerProposalCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {goals.map((d) =>
            read(
              d,
              <GoalCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {outbox.map((d) => (
            <OutboxCard key={d.id} d={d} onAnswer={onAnswer} t={t} />
          ))}
          {unknownResults.map((d) => (
            <UnknownResultCard key={d.id} d={d} onAnswer={onAnswer} t={t} />
          ))}
          {schedules.map((d) =>
            read(
              d,
              <ScheduleCard d={d} sessions={sessions} core={core} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {owner.filter((d) => d.owner?.type === 'design').map((d) => (
            <div key={d.id} className="deccard hosted" data-design-card>
              <AfterReading d={d} t={t} />
              <DesignAsk d={d} t={t} />
            </div>
          ))}
          {replies.map((v) =>
            read(
              owner.find((d) => d.id === v.id)!,
              <div className="deccard hosted" data-reply-card>
                <ReplyAsk v={v} t={t} send={(item, a) => core.answer(item, a, true)} />
              </div>,
            ),
          )}
          {proposals.map((d) =>
            read(
              d,
              <ProposalCard d={d} sessions={sessions} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {machinePolicies.map((d) =>
            read(
              d,
              <MachinePolicyCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {sealBrowser.map((d) =>
            read(
              d,
              <SealAgentBrowserCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {resets.map((d) =>
            read(
              d,
              <ResetCard d={d} sessions={sessions} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {owner.filter((d) => d.owner?.type === 'skill_install' || d.owner?.type === 'config_change').map((d) =>
            read(d, <LibraryCard d={d} core={core} t={t} />),
          )}
          {skillDiffs.map((d) =>
            read(
              d,
              <SkillDiffCard d={d} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {nights.map((d) => (
            <NightTidyCard key={d.id} d={d} core={core} onAnswer={onAnswer} t={t} />
          ))}
          {steps.map((d) =>
            d.owner?.type === 'step' ? (
              <StepCard key={d.id} d={d} core={core} onAnswer={onAnswer} t={t} />
            ) : isSignIn(d) ? (
              <SignInCard key={d.id} d={d} core={core} who={((s) => (s ? whoOf(s) : t('decisions.someSession')))(byId.get(d.session_id))} onAnswer={onAnswer} t={t} />
            ) : isFill(d) ? (
              <FillCard key={d.id} d={d} core={core} who={((s) => (s ? whoOf(s) : t('decisions.someSession')))(byId.get(d.session_id))} onAnswer={onAnswer} t={t} />
            ) : isHandsLease(d) ? (
              <HandsLeaseCard key={d.id} d={d} core={core} who={((s) => (s ? whoOf(s) : t('decisions.someSession')))(byId.get(d.session_id))} onAnswer={onAnswer} t={t} />
            ) : d.owner?.type === 'lease' ? (
              <LeaseCard key={d.id} d={d} onAnswer={onAnswer} t={t} />
            ) : (
              <HandoffCard core={core} key={d.id} d={d} onAnswer={onAnswer} t={t} />
            ),
          )}
          {setups.map((d) =>
            read(
              d,
              <SetupCard d={d} core={core} onAnswer={onAnswer} t={t} />,
            ),
          )}
          {unknownAsks.map((d) =>
            read(
              d,
              <UnknownOwnerCard d={d} t={t} />,
            ),
          )}
          {waiting.map((s) => (
            <DecisionCard key={s.id} session={s} onAnswer={onAnswer} onBack={onBack} hosted={{ age: age(t, Date.now() - oldest(s)), place: s.teammate && s.project !== home ? basename(s.project) : undefined }} focusAsk={ask?.to === s.id ? ask.n : undefined} onFocused={onFocused} onAnswered={onAnswered} t={t} note={s.id === front ? t('decisions.alsoInChat') : undefined} />
          ))}
        </>
      )}
      <LessonWeeks core={core} t={t} place={place} />
    </div>
  );
}

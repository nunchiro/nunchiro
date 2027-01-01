// Chat: the composer widget (split out of App.tsx, needs 183).
import { DIRECTION_STEP, dismissGoalChip, GoalChip, goalSignal, useGoalChipOff } from '../lead/goal'; // lead structure F3
import { coordinates } from '../lead/coordinator';
import { useTasks } from '../lead/tasks';
import { flushSync } from 'react-dom';
import { PLAIN } from '../plainText';
import { errorNote, notePlain, rawError, type Note } from '../errors';
import { CoreClient, CoreRefusal } from '../api';
import { hasTranscript } from './ChatView';
import { useOlderRemoteChat } from './remoteFallback';
import { download } from '../terminal/save';
import { chordOf, composerKey, label, merge } from '../keys';
import { Icon } from '../icons/Icon';
import { sessionName } from '../Sidebar';
import { useLeadName } from '../tree/leadName';
import { ChromeIcon } from '../chrome/icons';
import { ComposerMenu } from './ComposerMenu';
import { ContextChips } from './ContextChips';
import { ComposerStash } from './ComposerStash';
import { applyRestoreToBox, clearDockReveal, clearReviewStashFor, getReviewStash, getSavedSelection, saveSelection, takePendingRestore, useDockRevealedFor } from './reviewStash';
import { getDraft, setDraft } from '../composer-drafts';
import { copyText } from '../terminal/clipboard';
import { ContextRing, useSessionContext } from './ContextRing';
import { openInspector } from '../inspector/open';
import { PlusMenu } from '../chrome/PlusMenu';
import { agentState, status, stuckAgent, type Session } from '../types';
import { Picker } from '../picker/Picker';
import { PermChip } from './PermChip';
import { HandoffChip } from './HandoffChip';
import { openAgents } from '../settings/agents/open';
import { composerDrop, useImages } from '../images/attach';
import { ImageChips } from '../images/Chips';
import { handoffOf, type useSideChats } from './useSideChats';
import { boxText, useComposerSend } from './useComposerSend';
import { putRefs, refName, splitQuotes, takeRefs, useRefs } from './contextRefs';
import { Quoted } from './Rows';
import { clearPendingSteer } from './interrupt';
import { asks, cardHeldRows, takeHeld, useHeld, useRefused } from './held';
import { canContinueSession, restartable } from '../chrome/restart';
import { busyRow, copyOf, dropCopy, keepRow, takeRow, taking, useQueue } from './queued';
import { keepPlace, WaitingButtons } from './WaitingButtons';
import { push as pushUndo } from '../undo/store';
import type { RefObject } from 'react';
import type { T } from '../i18n';
import { AgentLogo } from '../tree/AgentLogo';
import { FOLLOWUP } from '../features/followup-default';
import { NightTidyCard } from '../bots/NightTidyCard';
import { DecisionCard, digitButton, focusCard, oncePerPress } from './DecisionCard'; // ticket 1030
import { childHandsAsks, HandsLeaseCard, HandsWaitRow, isHandsLease } from '../hands/LeaseCard';
import { FillCard, isFill } from '../hands/FillCard';
import { looksSecret, secretPlace } from '../hands/secret';
import { PasteGuard, SecretLock } from '../hands/SecretLock';
import { isSignIn, SignInCard } from '../hands/SignInCard';
import { OutboxCard } from '../lead/OutboxCard';
import { alsoInDecisions, asks as waitingAsks, rowPlan, type Item } from '../tree/decisions';
import { answered, DENY_NOTE_MAX, takesText } from '../queue/answer';
import { useFleet } from '../machines/fleet';
import { watchOnly } from '../machines/watch';
import { plain as shown } from './pending';
import type { OnAnswer } from '../tree/DecisionLine';
import type { Decision } from '../types';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { composerOffer } from '../features/pasted-server';
import './typed'; // the composer box's typed-only state (folder offers)
export { useQuoteHost } from './quote';
import { restartKeeping } from '../features/restart-keeping';
import { restartStart } from '../PermissionNeeded';
import { escaped, joinWords } from '../settings/agents/words';
import { AttachedChips, typingPing, WaitingLine } from '../queue/Knock';
import { clearHomed, useHomed } from './draftHome';
import { noteWrite, takeWrite } from './nunchiroWrites';
import { useTeamNow } from '../lead/lead';
import { forgetPrompt, useLandingReturn } from './landing';
import { LandingComposer, type Landing } from './LandingComposer';

/** A pane terminal's selection goes to the composer as a quote; nothing is sent. */
export const insertQuote = (composer: RefObject<HTMLTextAreaElement | null>) => (text: string) => {
  const el = composer.current;
  if (!el) return;
  const quote = text.replace(/\s+$/, '').split('\n').map((l) => `> ${l}`).join('\n');
  el.value = el.value ? `${el.value.replace(/\n*$/, '')}\n${quote}\n` : `${quote}\n`;
  el.dispatchEvent(new Event('input', { bubbles: true }));
  el.focus();
};

type Props = { first: boolean; pin?: string; /** The box stands under the chat of its session in a split (a side chat). */ split?: boolean } & Pick<ReturnType<typeof useComposerSend>, 'pressRow' | 'send' | 'uncertainSend' | 'pendingEnter' | 'setDrafts' | 'drafts' | 'grow' | 'steerNow' | 'backgroundSend' | 'stopAgent' | 'rowsToDraft'> &
  Pick<ReturnType<typeof useSideChats>, 'handoffs' | 'patchHandoff' | 'sideChats'> & {
    composerHidden: boolean;
    pinned: (pin: string) => Session | null;
    current: Session | null;
    termComposer: Record<string, boolean>;
    connected: boolean;
    images: ReturnType<typeof useImages>;
    t: T;
    core: CoreClient;
    setPaneNote: (note: Note) => void;
    bindings: ReturnType<typeof merge>;
    composer: RefObject<HTMLTextAreaElement | null>;
    closedText: { id: string; text: string } | null;
    run: (id: string) => void;
    placeText: (s: Session) => string;
    sessions: Session[];
    follow: (old: string, next: string, modelReplacement?: boolean) => void;
    resume: (s: Session) => void;
    resuming: boolean;
    /** Ticket 1030: the session in front, whose asks and Outbox cards show right above its composer (null: none). */
    front: string | null;
    onAnswer: OnAnswer;
    onRestoreDraft?: () => boolean;
    owner: Decision[];
    /** Opens the chat a waiting card belongs to, with its card in front. */
    onOpenAsk: (d: Decision) => void;
    landing: Landing;
  };

/** Ticket 1030: the floating card's height as `--dock-h`, so the output's last lines and its "new" chip stay clear of it.
 *  The dock is capped at 60% of the output above it (`--dock-max`), so it never covers the tabs; cards taller than the
 *  cap scroll in the dock (`data-over`), so every button stays reachable. The list of waiting messages is in the composer
 *  and moves the dock up, so it gets only the room that the card leaves at its lowest cap (`--wm-room`, `data-wm-full`). */
const DOCK_MIN = 120;
const LIST_GAPS = 8; // the margins of .wm-list (knock.css)
const dockHeight = (el: HTMLDivElement | null) => {
  if (!el) return;
  // A chat in a split measures its own output and keeps the room itself: the other chat has no card, or one of its own.
  // A box in a zone of its own floats its card there, for the main chat.
  const own = el.closest<HTMLElement>('.split, .sview') ?? document.querySelector<HTMLElement>('.sview');
  const pane = el.closest<HTMLElement>('.schat, .sview');
  const root = (own ?? document.documentElement).style;
  const host = el.parentElement; // the box: it stays when the last card goes
  let output: Element | null = null; // watched too: something above it can take its room
  const fit = () => {
    const chat = (own ?? document).querySelector('.chat:not([data-off]) .cscroll');
    if (chat !== output) {
      if (output) watch.unobserve(output);
      if (chat) watch.observe(chat);
      output = chat;
    }
    const out = chat?.getBoundingClientRect();
    const box = el.parentElement;
    if (out && box) {
      const list = box.querySelector<HTMLElement>('.wm-list')?.offsetHeight ?? 0;
      const room = Math.floor(el.getBoundingClientRect().bottom - out.top) + (list && list + LIST_GAPS) - DOCK_MIN - LIST_GAPS;
      box.style.setProperty('--wm-room', `${Math.max(0, room)}px`);
      box.toggleAttribute('data-wm-full', room < 28); // less than the height of its line
    }
    // A chat too low for a card over its output: the card stands above the box in the pane, which scrolls (`data-flow`).
    if (pane && box) {
      const head = pane.querySelector<HTMLElement>('.side-chat-head, :scope > .strip')?.offsetHeight ?? 0;
      // A chosen height holds the card too once it stands in the flow: count that height itself, or the rule flips for ever.
      const chosen = Math.min(parseFloat(box.parentElement!.style.flexBasis) || 0, pane.clientHeight * 0.65);
      const rest = Math.max(chosen, box.offsetHeight - (el.hasAttribute('data-flow') ? el.offsetHeight : 0));
      el.toggleAttribute('data-flow', pane.clientHeight - head - rest < DOCK_MIN);
    }
    const top = box?.getBoundingClientRect().top; // after the list has its height
    if (out && top !== undefined) el.style.setProperty('--dock-max', `${Math.max(DOCK_MIN, Math.floor((top - out.top) * 0.6))}px`);
    // There a menu above the box may be no higher than what scrolls above it: no scrolling reaches what lies over the start.
    if (pane && box && el.hasAttribute('data-flow')) box.style.setProperty('--menu-room', `${Math.max(60, Math.floor((box.querySelector('.cbox')?.getBoundingClientRect().top ?? 0) - pane.getBoundingClientRect().top + pane.scrollTop) - 8)}px`);
    else box?.style.removeProperty('--menu-room');
    // Scrolls only when over the cap: a scrolling box clips, and a card that fits keeps its whole ring and shadow.
    el.toggleAttribute('data-over', el.scrollHeight > el.clientHeight + 1);
    root.setProperty('--dock-h', el.hasAttribute('data-flow') ? '0px' : `${Math.ceil(el.offsetHeight)}px`);
  };
  // The dock itself stops growing at the cap, so its cards are watched too (and the cards that arrive later). A composer that
  // grows (the list of waiting messages) moves the dock up: it is measured again.
  const watch = new ResizeObserver(fit);
  const cards = () => [el, el.parentElement!, ...(pane ? [pane] : []), ...el.children].forEach((c) => watch.observe(c));
  const added = new MutationObserver(() => (cards(), fit()));
  cards();
  added.observe(el, { childList: true });
  window.addEventListener('resize', fit);
  return () => void (watch.disconnect(), added.disconnect(), window.removeEventListener('resize', fit), root.removeProperty('--dock-h'), host?.style.removeProperty('--menu-room'));
};

/** The composer of the focused session, or of a pinned one (`pin`). Its send path is useComposerSend's. */
const boxOf = (from: Element) => from.closest('.composer')?.querySelector<HTMLTextAreaElement>('.cbox textarea:not(.hoff-edit)') ?? null;

/** What waits for the user in `target`, by the kind of its card. Night tidy's docks in the chat of the bot it is for (the Chief's, or
 *  each bot's own without a Chief). */
const cardsOf = (target: Session, owner: Decision[]) => ({
  asks: waitingAsks(target.pending),
  out: owner.filter((d) => d.owner?.type === 'outward' && d.session_id === target.id),
  night: owner.filter((d) => d.owner?.type === 'night_tidy' && !!target.teammate && !target.machine && d.session_id === target.teammate),
  hands: owner.filter((d) => (isHandsLease(d) || isSignIn(d) || isFill(d)) && d.session_id === target.id),
});

export function ComposerWidget(props: Props) {
  // A split names its session by id alone: another one can have that id as its name.
  const target = !props.pin ? props.current : props.split ? (props.sessions.find((s) => s.id === props.pin) ?? null) : props.pinned(props.pin);
  const olderRemote = useOlderRemoteChat(target?.id);
  useLandingReturn(props.sessions, !props.pin && props.first && props.landing.ready, props.landing.close, props.rowsToDraft, props.setPaneNote, props.t);
  // Hidden, the request of the main chat stands in Decisions. A split keeps its card in the pane, without the box.
  if (props.composerHidden && !(props.split && target && Object.values(cardsOf(target, props.owner)).flat().length)) return null;
  // No tab in front: the box starts a session.
  if (!props.pin && !props.landing.active) return <LandingComposer {...props} />;
  // A closed shell keeps its composer: Save to file and the temporary $EDITOR copy of its scrollback live in it. A composer the owner pinned stays.
  // A running shell shows its terminal, which takes the keys itself. Seventh look (A S3-2): any ended one (it exited, or its
  // run ended with the core, not only a closed one) shows the read-only line with Restart, as an ended agent's tab does.
  if (!props.pin && target && (!hasTranscript(target) || olderRemote) && agentState(target) === 'running' && !props.termComposer[target.id]) return null;
  return <ComposerBody key={props.composerHidden ? 'cards' : 'box'} {...props} target={target} />; // a box that comes back is a new one: its effects watch it
}

/** The words of a message that waits, with its quotes as in the sent one. Only the quotes go apart: a tag here is typed, not
 *  a mark of the agent (`userParts`). */
function HeldText({ text, t }: { text: string; t: T }) {
  const v = splitQuotes(text);
  return <div className="queued-text"><Quoted quotes={v.quotes} t={t} />{v.text}</div>;
}

function ComposerBody({ first, pin, split, composerHidden, target, current, connected, images, pressRow, t, core, setPaneNote, bindings, handoffs, patchHandoff, sideChats, send, uncertainSend, pendingEnter, composer, setDrafts, drafts, grow, steerNow, backgroundSend, stopAgent, rowsToDraft, closedText, run, placeText, sessions, follow, resume, resuming, front, onAnswer, onRestoreDraft, owner, onOpenAsk }: Props & { target: Session | null }) {
  const name = target ? sessionName(target) : pin;
  const handoff = handoffOf(handoffs, target?.id);
  // v25-quiet-chat: the first message waiting for a startup dialog (held.ts); Edit and Esc put the words back in the box.
  const held = useHeld(target?.id);
  const context = useSessionContext(core, target, !!target && target.id === current?.id, connected);
  const refused = useRefused(target?.id);
  const queued = useQueue(target?.id);
  const team = useTeamNow();
  // Lead structure F3: the goal-run chip over the coordinator's composer, on fixed signals in the words about to go.
  const goalOff = useGoalChipOff(target?.id);
  const coordHere = !!target && coordinates(team, sessions, target);
  const namedLead = useLeadName(coordHere && !handoff?.fork && target.project !== team.home && team.coordinators?.[target.project] === target.id ? target : undefined);
  // The open tasks' titles count as names too; read only for the coordinator (no list is polled otherwise).
  const goalTasks = useTasks(core, coordHere && target ? target.project : null, connected, sessions).tasks.filter((x) => !x.closed).map((x) => x.title);
  const [goalHit, setGoalHit] = useState<string | null>(null); // the session whose words carry a goal run's signals now
  const goalOn = !!target && !goalOff && coordHere && goalHit === target.id && !!drafts[target.id];
  /** Set a test command only: the words go with the core's direction step. Enter and the send button send what was typed. */
  const goalStep = (box: HTMLTextAreaElement) => goalOn && box.value.trim() && !box.value.includes(DIRECTION_STEP.trim()) && (box.value += DIRECTION_STEP);
  const homed = useHomed(target?.id); // words that came home from the terminal (draftHome.ts)
  const refs = useRefs(target?.id); // context chips: a box with only chips still sends
  // Bash mode is the box's `data-shell` (useComposerSend grow sets it from a leading "!"); the placeholder follows it.
  const cbox = useRef<HTMLDivElement>(null);
  const [bash, setBash] = useState(false);
  const [composerFocused, setComposerFocused] = useState(false);
  const [imeComposing, setImeComposing] = useState(false);
  const dockRevealedFor = useDockRevealedFor();
  const dockTrack = useRef<{ sid: string | null; seen: Set<string>; deferred: Set<string> }>({ sid: null, seen: new Set(), deferred: new Set() });
  useEffect(() => {
    const el = cbox.current;
    if (!el) return;
    const sync = () => setBash(el.hasAttribute('data-shell'));
    sync();
    const watch = new MutationObserver(sync);
    watch.observe(el, { attributes: true, attributeFilter: ['data-shell'] });
    return () => watch.disconnect();
  }, []);
  // ⌘Z (nunchiroWrites.ts): the line a take-back leaves, by session.
  const [undone, setUndone] = useState<{ id: string; text: string } | null>(null);
  const setBox = (box: HTMLTextAreaElement, value: string) => {
    if (!target) return;
    box.value = value;
    grow(box);
    setDrafts((d) => ({ ...d, [target.id]: !!value }));
    setDraft(target.id, value);
  };
  /** ⌘Z: Nunchiro's newest write into this box while the box still shows it, else a message of another sender in the agent's
   *  box (an empty composer only); false leaves the key to the textarea's own undo. */
  const undoWrite = (box: HTMLTextAreaElement) => {
    if (!target) return false;
    const w = takeWrite(target.id, box.value);
    if (w) {
      const id = target.id;
      const done = () => {
        // The answer may come while the box shows another chat: that draft is not touched.
        if (box.dataset.draftFor === id) setBox(box, w.before);
        else if (getDraft(id) === w.after) setDraft(id, w.before);
        clearHomed(id);
        setUndone(w.line ? { id, text: w.line } : null);
      };
      const asked = w.undo?.();
      // Words going back to the terminal leave the box only once the core put them there; refused, they stay.
      if (asked instanceof Promise) void asked.then(done, (e) => (noteWrite(id, w), setPaneNote(errorNote(notePlain(t, e), e))));
      else done();
      return true;
    }
    if (box.value || !target.take_back) return false;
    void core.request({ op: 'take_back', id: target.id }).catch((e) => setPaneNote(errorNote(notePlain(t, e), e)));
    return true;
  };
  /** Words coming back to the box go ahead of whatever it already holds. */
  const toBox = (box: HTMLTextAreaElement, text: string) => {
    if (!target) return;
    const before = box.value;
    // A bash-mode box's "!" is not in its text: it goes back in, so the words below keep it once the mode is read again.
    const kept = boxText(box);
    box.value = kept ? `${text}\n${kept}` : text;
    noteWrite(target.id, { before, after: box.value }); // ⌘Z: words given back by a canceled send
    grow(box);
    setDrafts((d) => ({ ...d, [target.id]: true }));
    setDraft(target.id, boxText(box));
    box.focus();
  };
  const giveBackHeld = (box: HTMLTextAreaElement) => {
    const text = target && takeHeld(target.id);
    if (text) toBox(box, text);
  };
  /** A note whose button copies `words`: to the clipboard only, never into a box. */
  const offerCopy = (note: Exclude<Note, string>, words: string) => {
    const full: Note = { ...note, action: { label: t('chat.held.unknownCopy'), tip: t('chat.held.unknownCopy'), run: () => void copyText(words).then((ok) => setPaneNote(ok ? t('about.copied') : full)) } };
    setPaneNote(full);
  };
  /** A deleted message's Undo: it is the same line of its session's list again (`from`: `keepRow`), and only a press sends it. */
  const deleted = (id: string, text: string, from: string = crypto.randomUUID()) => pushUndo({ label: t('chat.held.deleted'), undo: () => void (keepRow(id, text, from) || offerCopy({ text: t('chat.held.notBack'), details: '', session: id }, text)) });
  // Held while a card waits (held.ts cardHeldRows); it goes in once the card is answered. Edit and Delete take it back.
  const { own: cardHeld, brief: briefHeld } = cardHeldRows((target as (Session & { send_log?: Parameters<typeof cardHeldRows>[0] }) | null)?.send_log);
  // Only this Mac's core takes a row back: `cancel_send` is not routed to another Mac.
  const canTake = !!target && !target.machine;
  /** Takes a row out of the core's queue; `then` runs only once the core confirmed that this press did it. */
  const takeBack = (row: (typeof cardHeld)[number], then: (id: string) => void) => {
    if (!target || !canTake || taking.has(row.id)) return;
    const id = target.id;
    taking.set(row.id, { line: copyOf(row.id)?.row });
    void core.request({ op: 'cancel_send', id, send: row.id }).then(
      () => {
        clearPendingSteer(id, row.id);
        forgetPrompt(row.id); // the start screen's prompt: its words are the owner's again
        // A message sent into Claude's turn is in the window's list too: that copy goes as well, or it comes back as a plain row.
        dropCopy(row.id);
        then(id);
      },
      (e) => {
        taking.delete(row.id);
        if (e instanceof CoreRefusal) return setPaneNote(errorNote(notePlain(t, e), e));
        // No answer proves nothing, so nothing goes back in the box. The list's own copy comes back by itself once the core
        // says canceled; words with no copy can be copied.
        const lost = { text: t('chat.held.unknown'), details: rawError(e), session: id };
        if (copyOf(row.id)) setPaneNote(lost);
        else offerCopy(lost, row.content);
      },
    );
  };
  // The reply is async: the box may show another session's draft by then (Codex w23 MUST), or be gone. The words go back
  // to their own session: into the box only while it still holds that session, else ahead of its saved draft.
  const editCardHeld = (box: HTMLTextAreaElement, row: (typeof cardHeld)[number]) =>
    takeBack(row, (id) => (box.isConnected && (box.dataset.draftFor ?? id) === id ? toBox(box, row.content) : rowsToDraft(id, row.content)));
  const deleteCardHeld = (button: HTMLButtonElement, row: (typeof cardHeld)[number]) => {
    const place = keepPlace(button);
    takeBack(row, (id) => (deleted(id, row.content, row.id), place()));
  };
  useFleet(); // a changed link opens or closes the box
  const watch = watchOnly(target?.machine);
  const stopShows = !!target && connected && !watch && agentState(target) === 'running' && status(target) === 'working'; // CHAT-STOP
  // Ticket 517: on Steer, Enter and the send-now chord trade places while the agent works; idle keys stay as they were.
  // Not for shells: a shell has no turn to interrupt, so Enter queues as on Queue.
  const swap = useFeatureSetting(FOLLOWUP)[0] === 'steer' && stopShows && target.kind !== 'shell';
  // Enter steers only plain text: send carries images, a handoff and a retry (ticket 526: the hint must say the same).
  const plain = !!target && !images.of(target.id).length && !handoff && !pendingEnter[target.id];
  const rowAct = stopShows ? t('composer.steerNow') : t('composer.queue.send');
  // Ticket 1056: Claude takes a send-now at its next step; ACP asks the agent to stop then sends; others stop the turn first.
  const rowTip = !stopShows ? t('composer.queue.sendTitle') : target?.kind === 'claude' ? t('composer.steerNowTitleClaude') : target?.kind === 'acp' ? t('composer.steerNowTitleAcp') : t('composer.steerNowTitle');
  // Ticket 1056: a held row says why it waits: a question or permission, rows ahead of it in the core's queue, or the turn.
  // The queue's own order: send_log is sorted by time, and a user row goes ahead of older wake lines.
  const heldLog = ((target as (Session & { send_queue?: { id: string; status: string; settle?: string | null }[] }) | null)?.send_queue ?? []).filter((r) => r.status === 'queued');
  // Ticket 1121: rows the core will not paste again (dropped past its re-paste bound, or no clean box read).
  const stopped = (target as (Session & { stopped_sends?: string[] }) | null)?.stopped_sends ?? [];
  const sendWaits = target?.send_waits ?? {};
  const stoppingTurn = Object.values(sendWaits).some((w) => w === 'stopping' || w === 'stop_slow');
  const heldWhy = (id?: string) => {
    if (id && stopped.includes(id)) return t(canTake ? 'chat.held.stopped' : 'chat.held.stoppedAway'); // first: every other line promises a later delivery
    // A row with no Edit here (a brief, a session on another Mac) does not name it.
    if (target && stuckAgent(target)) return t(canTake && id ? 'chat.held.stuck' : 'knock.why.stuck'); // ticket 1191: held in the core, never pasted
    const wait = id ? sendWaits[id] : undefined;
    if (wait === 'stopping') return t('chat.held.stopping');
    if (wait === 'stop_slow') return t('chat.held.stopSlow');
    if (wait === 'terminal_text') return t('knock.why.terminal_text');
    if (wait === 'switch') return t('chat.held.switch');
    if (wait === 'mode') return t('chat.held.mode');
    if (target && asks(target)) return t('chat.held.card');
    // Ticket 1094: the agent did not take it (its Enter was dropped); the core tries again when the agent is ready.
    if (id && heldLog.find((r) => r.id === id)?.settle?.startsWith('enter_dropped')) return t('chat.held.retry');
    // A new Codex seat whose start is not over (the core's `start_held`): no turn runs, the core waits out Codex's own start questions.
    if ((target as (Session & { start_held?: boolean }) | null)?.start_held) return t('chat.held.starting');
    const ahead = id ? heldLog.findIndex((r) => r.id === id) : -1;
    if (ahead > 0) return t('chat.held.behind', { n: ahead });
    // With no turn running and no reason from the core, only the agent's box is left: never a turn that is not there.
    return wait === 'turn' || target?.attention.working ? t('chat.held.working') : t('chat.held.input');
  };
  // Typing deferral: defer only newly arriving cards while actively typing / composing IME in the
  // focused composer; cards already visible before typing started stay visible (Shift+Tab keeps working).
  // A chat in a split has its cards too, unless the box of the session in front shows them already.
  const inFront = !!target && (split ? target.id !== front : !pin && target.id === front);
  const { asks: rawAsks, out: rawOut, night: rawNight, hands: rawHands } = inFront ? cardsOf(target, owner) : { asks: [], out: [], night: [], hands: [] };
  // While an agent waits for a sign-in here, or one that this chat started, the box has a lock button and holds back a
  // pasted password: every box, also a pinned one and one of a chat that is not in front.
  const secretAsk = target ? [...owner.filter((d) => d.session_id === target.id), ...childHandsAsks(target, owner, sessions).map((w) => w.d)].find(secretPlace) : undefined;
  const [guard, setGuard] = useState<{ card: string; text: string; next: boolean } | null>(null);
  const guarded = guard && guard.card === secretAsk?.id ? guard : null;
  // The held text goes with its card.
  if (guard && !guarded) setGuard(null);
  const allDockIds = [...rawAsks, ...rawOut, ...rawNight, ...rawHands].map((d) => d.id);
  const activelyTyping = !!target && composerFocused && (!!drafts[target.id] || bash || imeComposing);
  const revealed = !!target && dockRevealedFor === target.id;
  const track = dockTrack.current;
  const trackSid = inFront ? target.id : null;
  if (track.sid !== trackSid) {
    track.sid = trackSid;
    track.seen = new Set(allDockIds);
    track.deferred = new Set();
  } else {
    const liveSet = new Set(allDockIds);
    for (const id of track.seen) if (!liveSet.has(id)) track.seen.delete(id);
    for (const id of track.deferred) if (!liveSet.has(id)) track.deferred.delete(id);
    if (!activelyTyping || revealed) {
      track.deferred.clear();
      for (const id of allDockIds) track.seen.add(id);
    } else {
      for (const id of allDockIds) {
        if (!track.seen.has(id)) {
          track.seen.add(id);
          track.deferred.add(id);
        }
      }
    }
  }
  // Ticket 1030: the card of the session in front; its keys act only while it has focus (Shift+Tab from the box).
  const dockAsks = rawAsks.filter((d) => !track.deferred.has(d.id));
  // Ticket 1097: the card's first item is a question with a "Type something" option (the card's own box, S2-7): what the box
  // sends goes as that option's answer, as T3 Code's composer does, not as a message held behind the card.
  // Never from a split: its card is answered by a click, or by keys inside the card.
  const asked = split ? undefined : (dockAsks[0] as Item | undefined);
  const typeAt = target && asked?.kind === 'question' && !answered(asked.id) && !rowPlan([asked], target, t).note ? asked.choices.findIndex((c) => takesText(c.label)) : -1;
  const answersText = typeAt >= 0 && !bash ? t('composer.answersCard', { option: shown(asked!.choices[typeAt].label).trim().replace(/\.$/, '') }) : '';
  const hint = watch ? '' : target ? (agentState(target) === 'running' ? (target.kind !== 'shell' && asks(target) ? (answersText || t('composer.waitsHint')) + (asked?.kind === 'question' && !bash ? ` ${t('composer.digitsCard')}` : '') + (dockAsks.length ? ` ${t('composer.toCard')}` : '') : bash ? t('composer.bashPlaceholder') : t(target.kind === 'acp' ? 'composer.placeholderAcp' : 'composer.placeholder')) : '') : pin ? t('composer.notRunning', { pin }) : t('composer.open');
  // An empty box is as high as its hint: a waiting question or a long language needs more lines than the lowest height has.
  useLayoutEffect(() => {
    const box = cbox.current?.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)');
    if (box && !box.value) grow(box, true, false); // as the user's own typing, which keeps bash mode
  }, [hint]); // eslint-disable-line react-hooks/exhaustive-deps
  const answerCard = (box: HTMLTextAreaElement) => {
    const text = box.value.trim();
    // shortcut: words past the card box's 500-character limit, or with an image, go the held way; upgrade if a real answer needs either.
    // A command of shell mode is no answer.
    if (!target || typeAt < 0 || box.closest('.cbox')?.hasAttribute('data-shell') || !text || text.length > DENY_NOTE_MAX || images.of(target.id).length) return false;
    const p = onAnswer(asked!, { type: 'choose_with', index: typeAt, text });
    if (!p) return false;
    clearReviewStashFor(target.id);
    box.value = '';
    grow(box);
    setDrafts((d) => ({ ...d, [target.id]: false }));
    setDraft(target.id, '');
    // The refusal is late: the box can show another session by then (as `editCardHeld`).
    const own = target.id;
    void p.catch((e) => (box.isConnected && (box.dataset.draftFor ?? own) === own ? toBox(box, text) : rowsToDraft(own, text), setPaneNote(errorNote(notePlain(t, e), e))));
    return true;
  };
  const dockOut = rawOut.filter((d) => !track.deferred.has(d.id));
  const dockNight = rawNight.filter((d) => !track.deferred.has(d.id));
  const dockHands = rawHands.filter((d) => !track.deferred.has(d.id));
  // Ticket 1130 C6 (owner Q2; mockup docs/design/first-use-b-1130/mockup.html #c6): a pasted stdio `claude mcp add` line
  // shows one offer row with the name and the whole command. Nothing is added before the click; the text stays in the box
  // and Enter still sends it. The add is Settings > Skills & hooks' own sealed `extensions_mcp_add` (env values never
  // saved). An idle agent restarts on its conversation; a busy one is never restarted by this button.
  const [offer, setOffer] = useState<(NonNullable<ReturnType<typeof composerOffer>> & { sid: string }) | null>(null);
  const [mcpAdded, setMcpAdded] = useState<{ name: string; restarted: boolean; kept: boolean; project: string } | null>(null);
  const [adding, setAdding] = useState(false);
  // Only on a change of drafts: a send empties the box (drafts false), and the offer goes with it.
  useEffect(() => void (offer && !drafts[offer.sid] && setOffer(null)), [drafts]); // eslint-disable-line react-hooks/exhaustive-deps
  // Only Claude and Codex get such a server (extensions.tsx OWN_MCP): a restart would do nothing for another agent.
  const offers = !!target && (target.kind === 'claude' || target.kind === 'codex') && !target.side_chat && !sideChats.includes(target.id) && agentState(target) === 'running';
  const shownOffer = offers && offer?.sid === target.id && drafts[target.id] ? offer : null;
  const restartsNow = offers && status(target) === 'idle';
  const keeps = restartsNow && !!restartStart(target).resume;
  const addOffered = async (box: HTMLTextAreaElement | null | undefined) => {
    if (!target || !shownOffer || !box || adding) return;
    const [s, o, restart] = [target, shownOffer, restartsNow];
    setAdding(true);
    try {
      await core.request({ op: 'extensions_mcp_add', name: o.name, command: o.command });
    } catch (e) {
      return setPaneNote(errorNote(notePlain(t, e), e));
    } finally {
      setAdding(false);
    }
    // The pasted line leaves the box, so Enter cannot send it by mistake (before the restart copies the draft over).
    // The add is async: the shared box may hold another session's draft by now, so only its own text is changed.
    const own = (box.dataset.draftFor ?? s.id) === s.id;
    const left = (own ? box.value : getDraft(s.id)).replace(o.line, '').trim();
    if (own) (box.value = left), grow(box);
    setDrafts((d) => ({ ...d, [s.id]: !!left }));
    setDraft(s.id, left);
    setOffer(null);
    setMcpAdded({ name: o.name, restarted: restart, kept: restart && keeps, project: s.project });
    // The core closes only an idle session (close_idle): one that started a turn meanwhile keeps it and gets the server
    // at its next restart, which is the "Add for new sessions" outcome.
    if (restart)
      await restartKeeping(core, s).catch((e) => {
        setMcpAdded((a) => a && { ...a, restarted: false, kept: false });
        if (!rawError(e).includes('is busy: not closed')) setPaneNote(errorNote(notePlain(t, e), e));
      });
  };
  const editRow = (rowId: string, button: HTMLElement) => {
    const box = button.closest('.composer')?.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)');
    if (!target || !box) return; // the row stays: without a box its text would have nowhere to land
    const row = takeRow(target.id, rowId);
    if (row) toBox(box, row.text);
  };
  const deleteRow = (rowId: string, button: HTMLButtonElement) => {
    if (!target) return;
    const place = keepPlace(button);
    const row = takeRow(target.id, rowId);
    if (!row) return; // sent, or another window took it
    deleted(target.id, row.text, rowId);
    place();
  };
  const waiting = queued?.rows.filter((r) => !r.kept).length ?? 0;
  // Floats over the output's bottom edge: an arrival never resizes the composer or the terminal (answer-strip rule).
  const dock = target && dockAsks.length + dockOut.length + dockNight.length + dockHands.length > 0 && (
    <div className="dock" ref={dockHeight} onKeyDownCapture={oncePerPress}>
      {dockNight.map((d) => (
        <div key={d.id} className="dock-out dock-fit">
          <NightTidyCard d={d} core={core} onAnswer={onAnswer} t={t} />
          <p className="dc-hint dc-also">{t('decisions.alsoInDecisions')}</p>
        </div>
      ))}
      {dockOut.map((d) => (
        <div key={d.id} className="dock-out">
          <OutboxCard d={d} onAnswer={onAnswer} t={t} />
          <p className="dc-hint dc-also">{t('decisions.alsoInDecisions')}</p>
        </div>
      ))}
      {dockHands.map((d) => (
        <div key={d.id} className="dock-out">
          {((Card) => <Card d={d} core={core} who={sessionName(target)} onAnswer={onAnswer} t={t} />)(isSignIn(d) ? SignInCard : isFill(d) ? FillCard : HandsLeaseCard)}
          <p className="dc-hint dc-also">{t('decisions.alsoInDecisions')}</p>
        </div>
      ))}
      {dockAsks.length > 0 && (
        <DecisionCard
          session={target}
          docked
          onAnswer={(d, a, confirmed) => {
            const card = document.activeElement?.closest('.dc-item');
            const p = onAnswer(d, a, confirmed);
            // Words typed in the card go with it when its tab is left: a late refusal gives them back to the chat they were for.
            if (a.type === 'choose_with') p?.catch(() => card?.isConnected || rowsToDraft(target.id, a.text));
            return p;
          }}
          onBack={() => {
            clearDockReveal();
            // With no box the pane takes the focus: a key must not stay on a button of the card.
            if (split) (cbox.current?.querySelector<HTMLElement>('textarea:not(.hoff-edit)') ?? document.activeElement?.closest<HTMLElement>('.split'))?.focus();
            else if (!onRestoreDraft?.()) composer.current?.focus();
          }}
          onAnswered={() => {
            clearDockReveal();
            if (!split && getReviewStash() && target.pending.length <= 1) onRestoreDraft?.();
          }}
          t={t}
          note={split || dockAsks.some(alsoInDecisions) ? t('decisions.alsoInDecisions') : undefined}
        />
      )}
    </div>
  );
  // The boxes are hidden: the card of a split stands at the bottom of its chat alone.
  if (composerHidden) return dock && <div className="composer" data-cards-only="">{dock}</div>;
  return (
    <div className="composer" data-hint-region="composer" data-pinned={pin ? '' : undefined}>
      {target && queued && (
        <div className="qlist" role="group" aria-label={t('composer.queue.label')}>
          <p className="qhead">
            {!waiting ? (
              <><b>{t('composer.queue.kept')}</b>{t('composer.queue.stoppedNote')}</>
            ) : queued.paused ? (
              <><b>{t('composer.queue.stopped')}</b>{t('composer.queue.stoppedNote')}</>
            ) : (
              <><b><span aria-hidden="true">⏳ </span>{t('composer.queue.head', { n: waiting })}</b>{t('composer.queue.note')}</>
            )}
          </p>
          {queued.rows.map((r, i) => {
            const off = !connected || busyRow(queued, r.id) || !!r.sent;
            const name = (action: string) => t('composer.queue.rowAction', { n: i + 1, action });
            // Ticket 1087: a saved image goes as its path line (useComposerSend v1b-05); the row names it as its chip did.
            const { quotes, text } = splitQuotes(r.text);
            const lines = text.split('\n');
            const pic = (l: string) => l.startsWith('/') && l.includes(`/images/${target.id}/`);
            const pics = lines.filter(pic).length;
            const words = <span className="qt" title={text}>{lines.filter((l) => !pic(l)).join(' ')}</span>;
            return (
              <div className="qrow" key={r.id}>
                <span className="qn">{i + 1}</span>
                {quotes.length ? (
                  <span className="qsaid">
                    {/* One tooltip for all: a chip that is cut off has none of its own. */}
                    <span className="qquotes" title={quotes.map((q) => q.text).join('\n\n')}>
                      {quotes.map((q, k) => (
                        <span className="cchip said" key={k}>
                          <AgentLogo kind={target.kind} name={target.acp_agent ?? undefined} size={12} />
                          <span className="cchip-t">{refName({ kind: 'quote', ...q })}</span>
                        </span>
                      ))}
                    </span>
                    {words}
                  </span>
                ) : words}
                {Array.from({ length: pics }, (_, k) => (
                  <span className="qimg" key={k}>{t('composer.imageN', { n: k + 1 })}</span>
                ))}
                {r.sent ? <span className="qn qsent" role="status">{t(stopped.includes(r.sent.send) ? 'composer.queue.stopped' : 'composer.queue.sentWaiting')}</span> : r.kept && <span className="qn qkept" role="status">{t('composer.queue.kept')}</span>}
                <span className="qacts">
                  <WaitingButtons t={t} name={name} disabled={off} onEdit={(b) => editRow(r.id, b)} onDelete={(b) => deleteRow(r.id, b)} />
                  <button className="qa" type="button" disabled={off || (stopShows && stoppingTurn) || (!stopShows && asks(target))} title={rowTip} aria-label={name(rowAct)} onClick={() => void pressRow(target, r.id)}>{rowAct}</button>
                </span>
              </div>
            );
          })}
        </div>
      )}
      {/* The Assistant's folders the owner gave in a message (folder_grant.rs): a quiet line each, with Remove. */}
      {target?.folders?.map((folder) => (
        <p key={folder} className="dc-hint folder-given" role="status" data-folder={folder}>
          {t('composer.folder.given', { folder })}{' '}
          <button type="button" className="mo-x" data-act="folder-remove" onClick={() => void core.request({ op: 'folder_remove', id: target.id, folder }).catch((e) => setPaneNote(errorNote(notePlain(t, e), e)))}>
            {t('composer.folder.remove')}
          </button>
        </p>
      ))}
      {inFront && childHandsAsks(target, owner, sessions).map((w) => <HandsWaitRow key={w.d.id} head={target} {...w} onOpen={onOpenAsk} t={t} />)}
      {dock}
      {guarded && <PasteGuard next={guarded.next} onAllow={() => (setGuard({ ...guarded, next: true }), composer.current?.focus())} onClose={() => setGuard(null)} t={t} />}
      {shownOffer && (
        <div className="mcp-offer" role="group" aria-label={t('composer.mcp.offer', { name: shownOffer.name })}>
          <div className="mo-t">
            <b>{t('composer.mcp.offer', { name: shownOffer.name })}</b>
            <button type="button" className="btn p" disabled={adding} aria-busy={adding || undefined} onClick={(e) => void addOffered(e.currentTarget.closest('.composer')?.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)'))}>
              {t(restartsNow ? 'composer.mcp.restart' : 'composer.mcp.forNew')}
            </button>
            <button type="button" className="mo-x" aria-label={t('mw.dismiss')} onClick={() => setOffer(null)}>
              ×
            </button>
          </div>
          <span className="mono">{escaped(joinWords(shownOffer.command))}</span>
          <small>{restartsNow ? `${t('composer.mcp.runs')}${keeps ? ` ${t('composer.mcp.keeps')}` : ''}` : t('composer.mcp.busy', { session: name ?? '', name: shownOffer.name })}</small>
          {shownOffer.dropped.length > 0 && <small>{t('firstUse.mcp.envDropped', { names: shownOffer.dropped.join(', ') })}</small>}
        </div>
      )}
      {target && mcpAdded && !shownOffer && target.project === mcpAdded.project && (
        <div className="mcp-offer" role="status">
          <div className="mo-t">
            <b className="ok-line">{t(mcpAdded.restarted ? 'composer.mcp.restarted' : 'firstUse.mcp.added', { name: mcpAdded.name })}</b>
            <span className="mo-seal">{t('composer.mcp.sealed')}</span>
            <button type="button" className="mo-x" aria-label={t('mw.dismiss')} onClick={() => setMcpAdded(null)}>
              ×
            </button>
          </div>
          <small>{`${mcpAdded.kept ? `${t('composer.mcp.kept')} ` : ''}${t('composer.mcp.listed')}`}</small>
        </div>
      )}
      {target && goalOn && (
        <div className="goal-row">
        <GoalChip
          t={t}
          onJudge={(from) => {
            const box = boxOf(from);
            if (box) (goalStep(box), void send(box, target));
          }}
          onJust={(from) => {
            const box = boxOf(from);
            dismissGoalChip(target.id);
            if (box) void send(box, target);
          }}
        />
        </div>
      )}
      {target && <WaitingLine key={target.id} session={target} team={team} core={core} t={t} />}
      {/* v1b-05: paste and drop of images, and their chips */}
      <div className="cbox" ref={cbox} {...composerDrop(images, target?.id)}>
        {target && <ContextChips session={target} sessions={sessions} t={t} />}
        {target && <ImageChips chips={images.of(target.id)} error={images.error(target.id)} onRemove={(id) => images.remove(target.id, id)} />}
        {target && handoff && (
          <HandoffChip
            leadNotice={namedLead
              ? target.machine ? t('lead.coord.handoff', { name: namedLead }) : t('lead.coord.handoffMoves')
              : undefined}
            sideChat={!!handoff.fork && (target.side_chat || sideChats.includes(target.id))}
            t={t}
            pending={handoff}
            onEdit={(text) => patchHandoff(target.id, (h) => ({ ...h, text }))}
            onCancel={() => patchHandoff(target.id, () => null)}
            onSend={(from) => void send(from.closest('.cbox')!.querySelector('textarea:not(.hoff-edit)')!, target)}
          />
        )}
        {target && <AttachedChips session={target} team={team} core={core} t={t} />}
        {target && homed && (
          <p className="chint" role="status" data-homed="">
            {t('home.note')} <kbd className="kbd">⌘Z</kbd> {t('home.undo')}
          </p>
        )}
        {target && undone?.id === target.id && (
          <p className="chint" role="status" data-undone="">
            {undone.text}
          </p>
        )}
        {target && held !== undefined && (
          <div className="queued held" role="status">
            <b>{t('chat.held.lead')}</b> <HeldText text={held} t={t} />
            <WaitingButtons t={t} esc onEdit={(b) => giveBackHeld(boxOf(b)!)} onDelete={(b) => {
              const place = keepPlace(b);
              const text = takeHeld(target.id);
              if (text) (deleted(target.id, text), place());
            }} />
          </div>
        )}
        {briefHeld && (
          <p className="queued held" role="status">
            <b>{stopped.some((id) => !cardHeld.some((r) => r.id === id)) ? t('chat.held.stoppedAway') : heldWhy()}</b> <span className="queued-text">{t('chat.row.brief')}</span>
          </p>
        )}
        {cardHeld.map((r, i) => (
          <div key={r.id} className="queued held" role="status">
            <b>{heldWhy(r.id)}</b> <HeldText text={r.content} t={t} />
            {canTake && <WaitingButtons t={t} esc={!stopShows && held === undefined && i === cardHeld.length - 1} onEdit={(b) => editCardHeld(boxOf(b)!, r)} onDelete={(b) => deleteCardHeld(b, r)} />}
          </div>
        ))}
        {target && held !== undefined && refused && <p className="chint held-why" role="status">{t('chat.held.second')}</p>}
        {target && answersText && drafts[target.id] && <p className="chint" role="status">{answersText}</p>}
        {target && uncertainSend[target.id] && <p className="chint" role="status">{t('chat.handoff.unknown')}</p>}
        {target && pendingEnter[target.id] && <p className="chint" role="status">{t('chat.handoff.retry')}</p>}
        <label className="sr" htmlFor={first ? 'composer' : undefined}>
          {t('composer.label', { name: name ?? t('composer.sessionFallback') })}
        </label>
        <textarea
          {...PLAIN}
          id={first ? 'composer' : undefined}
          data-kind={target?.kind}
          ref={(el) => {
            if (first) composer.current = el;
            // V2.5-54 A8: a box meeting another session than the one it last held (a tab switch, or a new box) keeps the old
            // session's text as its draft and shows this one's. The box's own text is the truth at that moment.
            if (el && target && el.dataset.draftFor !== target.id) {
              if (el.dataset.draftFor) {
                saveSelection(el.dataset.draftFor, el);
                setDraft(el.dataset.draftFor, (el.closest('.cbox')?.hasAttribute('data-shell') ? '!' : '') + el.value);
              }
              const restore = takePendingRestore(target.id);
              if (restore) {
                applyRestoreToBox(el, restore, grow);
                requestAnimationFrame(() => {
                  if (el.isConnected && el.dataset.draftFor === restore.sessionId) {
                    applyRestoreToBox(el, restore, grow);
                  }
                });
              } else {
                el.value = getDraft(target.id);
                el.dataset.draftFor = target.id;
                grow(el);
                const savedSel = getSavedSelection(target.id);
                if (savedSel && el.value) {
                  try {
                    el.setSelectionRange(savedSel.start, savedSel.end, savedSel.direction);
                    el.scrollTop = savedSel.scrollTop;
                  } catch {
                    // Ignore selection errors on disabled textarea.
                  }
                }
              }
              if (el.value) setDrafts((d) => (d[target.id] ? d : { ...d, [target.id]: true }));
            } else if (el && target) {
              const restore = takePendingRestore(target.id);
              if (restore) {
                applyRestoreToBox(el, restore, grow);
                if (el.value) setDrafts((d) => (d[target.id] ? d : { ...d, [target.id]: true }));
              }
            }
          }}
          aria-label={first ? undefined : t('composer.label', { name: name ?? t('composer.sessionFallback') })}
          aria-describedby={first && target && (watch || agentState(target) !== 'running') ? 'composer-why' : undefined}
          // While Continue starts the session the box takes words (they follow the new id as its draft); Enter waits below.
          disabled={!connected || !target || watch || (agentState(target) !== 'running' && !resuming)}
          placeholder={hint}
          onPaste={(e) => {
            const pasted = e.clipboardData.getData('text/plain');
            const allowed = !!guarded?.next && guarded.text === pasted;
            if (secretAsk && !allowed && looksSecret(pasted)) return (e.preventDefault(), setGuard({ card: secretAsk.id, text: pasted, next: false }));
            if (guarded) setGuard(null);
            const o = offers && target ? composerOffer(pasted) : null;
            if (o && target) setOffer({ ...o, sid: target.id });
          }}
          onFocus={() => setComposerFocused(true)}
          onBlur={(e) => {
            setComposerFocused(false);
            if (target) saveSelection(target.id, e.currentTarget);
          }}
          onCompositionStart={() => setImeComposing(true)}
          onCompositionEnd={() => setImeComposing(false)}
          onCompositionUpdate={() => typingPing(core, target)}
          onInput={(e) => {
            const el = e.currentTarget; // read now: the updater below runs after the event is gone
            typingPing(core, target); // the gap rule: another sender's message waits while the owner types
            if (target) clearHomed(target.id); // his own edit: the line about the words from the terminal goes
            if (undone) setUndone(null);
            // Bash mode opens on a "!" typed at the start, or on a write of our own (a menu pick, Apply, recall: no inputType).
            // A paste, or typing after a pasted "!important", leaves its "!" as text.
            const ie = e.nativeEvent as InputEvent;
            grow(el, true, !ie.inputType || (ie.inputType === 'insertText' && !!ie.data?.startsWith('!') && el.selectionStart === ie.data.length));
            if (offer && offer.sid === target?.id && !el.value.includes(offer.line)) setOffer(null); // the pasted line was edited away
            if (!target) return;
            clearReviewStashFor(target.id);
            const typed = !!el.value;
            if (coordHere) setGoalHit(goalSignal(el.value, sessions.filter((s) => s.project === target.project && s.id !== target.id), goalTasks) ? target.id : null); // a new state only when the answer changes
            setDrafts((d) => (!!d[target.id] === typed ? d : { ...d, [target.id]: typed })); // same answer: no new object, no re-render per key
            setDraft(target.id, (el.closest('.cbox')?.hasAttribute('data-shell') ? '!' : '') + el.value); // a draft keeps its bash mode
          }}
          onKeyDown={(e) => {
            // Backspace in an empty bash-mode box leaves bash mode (Claude Code's own key).
            if (e.key === 'Backspace' && !e.currentTarget.value && bash && !e.nativeEvent.isComposing && e.keyCode !== 229) {
              e.preventDefault();
              e.currentTarget.closest('.cbox')?.removeAttribute('data-shell');
              if (target) setDraft(target.id, ''); // the saved draft held "!" for the mode: a reload must not bring it back
              return;
            }
            // ⌘Z takes out what Nunchiro put in (nunchiroWrites.ts); otherwise it is the box's own undo.
            if (e.code === 'KeyZ' && e.metaKey && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.nativeEvent.isComposing && undoWrite(e.currentTarget)) return e.preventDefault();
            // Ticket 1030: Shift+Tab goes to the card above (its first safe action), where 1 and 3 answer.
            if (e.key === 'Tab' && e.shiftKey && !e.nativeEvent.isComposing && dockAsks.length && focusCard(e.currentTarget.closest('.composer')?.querySelector('.deccard.docked'))) return e.preventDefault();
            // Ticket 1097: in an empty box a digit answers the card above, as Claude Code's own prompt takes it (T3 Code and Orca
            // too); after any text it is text. digitButton keeps a risky permission to focus then Enter. The key's code, as the
            // card's own keys: under a Korean input source e.key may not be the digit. Never with Shift: "!" is the shell cue
            // (ticket 1044) and "@" a mention, and neither may answer (review r2 MUST).
            // In shell mode the box is empty after "!", but the digit belongs to the command: it never presses the card.
            if (!split && !e.currentTarget.value && !e.currentTarget.closest('.cbox')?.hasAttribute('data-shell') && dockAsks.length && !e.shiftKey && !e.metaKey && !e.ctrlKey && !e.altKey && !e.nativeEvent.isComposing && e.keyCode !== 229) {
              const button = digitButton(e.currentTarget.closest('.composer')?.querySelector('.deccard.docked'), /^Digit([1-9])$/.exec(e.code)?.[1] ?? '');
              if (button) return (e.preventDefault(), void (e.repeat || button.click())); // one press, one answer
            }
            // A held message waits on a pending ask, which reads "waiting" (no Stop; Esc would answer the dialog), so this Esc only
            // gives the words back; once nothing is held and the agent works, the next Esc reaches CHAT-STOP below (V2.5-82).
            if (e.key === 'Escape' && held !== undefined && !e.nativeEvent.isComposing && e.keyCode !== 229) return (e.preventDefault(), giveBackHeld(e.currentTarget));
            if (e.key === 'Escape' && canTake && cardHeld.length && !stopShows && !e.nativeEvent.isComposing && e.keyCode !== 229) return (e.preventDefault(), editCardHeld(e.currentTarget, cardHeld[cardHeld.length - 1]));
            // v2-3b: Esc drops a pending handoff (an IME's Esc is its own).
            if (e.key === 'Escape' && handoff && target && !e.nativeEvent.isComposing && e.keyCode !== 229) return (e.preventDefault(), patchHandoff(target.id, () => null));
            // CHAT-STOP: Esc stops the working agent; a held key and an IME's Esc do not.
            if (e.key === 'Escape' && stopShows && target && !e.nativeEvent.isComposing && e.keyCode !== 229) {
              e.preventDefault();
              if (!e.repeat) stopAgent(target);
              return;
            }
            // Enter that commits a Hangul syllable is the IME's, never a send.
            if (e.key !== 'Enter' || e.nativeEvent.isComposing || e.keyCode === 229) return;
            // v25-sendkeys: Ctrl+Enter sends it now, Cmd+Enter starts a session with it and stays here; Shift+Enter is
            // the newline under both.
            const chord = chordOf(e);
            const steerKey = composerKey(bindings, chord) === 'steerNow';
            const background = composerKey(bindings, chord) === 'backgroundSend';
            if (!steerKey && !background && e.shiftKey) return;
            // On swap the chord falls to send, which queues. An empty box must not steer the top queued row.
            const steer = swap && target ? !steerKey && !background && plain && (!!e.currentTarget.value.trim() || (refs.length > 0 && !bash)) : steerKey;
            e.preventDefault();
            if (e.repeat) return; // one press, one message: the draft can have come back under a key that stays down
            if (target && agentState(target) !== 'running') return; // still starting after Continue: the words stay in the box
            if (steer && !(split && target && asks(target))) return void steerNow(e.currentTarget, target); // in a split a question waits for its card
            if (background) return void backgroundSend(e.currentTarget, target);
            if (answerCard(e.currentTarget)) return;
            void send(e.currentTarget, target);
          }}
        />
        {watch && (
          <div className="whyline">
            <span className="why" id={first ? 'composer-why' : undefined}>{t('machineUi.readOnlyReason')}</span>
          </div>
        )}
        {target && !watch && agentState(target) !== 'running' && (
          <div className="whyline">
            <span className="why" id={first ? 'composer-why' : undefined}>{target.state === 'running' ? t('composer.agentEnded') : target.folder_gone ? t('walk5.composer.folderGone', { name: sessionName(target) }) : target.ended_ask ? t('walk5.composer.endedAsk', { name: sessionName(target), ask: target.ended_ask }) : target.state === 'exited' ? t('composer.exited', { name: sessionName(target) }) : target.state === 'failed' ? t('composer.failed', { name: sessionName(target) }) : target.state === 'resumable' ? t('walk5.composer.resumable', { name: sessionName(target) }) : target.state === 'closed' ? t('walk5.composer.closed', { name: sessionName(target) }) : t('composer.state', { name: sessionName(target), state: target.state })}</span>
            {/* Ticket 371 item 17: an agent that ended inside an open terminal is not restartable (its state is still running). */}
            {restartable(target) && !sideChats.includes(target.id) && (
              <button type="button" className="btn" disabled={!connected || resuming} title={t(canContinueSession(target) ? 'composer.resumeTitle' : 'composer.restartTitle')} onClick={(e) => {
                const box = e.currentTarget.closest('.composer')?.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)');
                flushSync(() => void resume(target)); // the box unlocks now, so typing straight after Continue lands in it
                box?.focus();
              }}>
                {t(canContinueSession(target) ? 'history.continue' : 'composer.restart') /* ticket 1025: one word with History's row */}
              </button>
            )}
          </div>
        )}
        {/* v1a-68 r4 (needs 78): a closed shell's text lives in the core's memory; Save to file keeps it. */}
        {target && target === current && closedText?.id === target.id && (
          <span className="keeps">
            <button
              className="keep"
              onClick={() =>
                void download(sessionName(target), closedText.text).then(
                  (path) => setPaneNote(path && path !== 'cancelled' ? t('mw.composer.savedTo', { path }) : ''),
                  (e) => setPaneNote(errorNote(t('err.note.notSaved', { error: notePlain(t, e) }), e)),
                )
              }
            >
              {t('mw.composer.saveFile')}
            </button>
            <button className="keep" title={t('mw.composer.tempTip')} onClick={() => run('terminal.edit')}>
              {t('mw.composer.tempCopy', { editor: '$EDITOR' })}
            </button>
          </span>
        )}
        <div className="chips">
          {target && <PlusMenu disabled={watch || agentState(target) !== 'running'} onFiles={(files) => void images.add(target.id, files)} />}
          {secretAsk && <SecretLock key={secretAsk.id} d={secretAsk} core={core} onText={(text) => composer.current && toBox(composer.current, text)} onError={(e) => setPaneNote(errorNote(notePlain(t, e), e))} t={t} />}
          <ComposerMenu core={core} session={target} sessions={sessions} t={t} />
          <ComposerStash session={target} name={name ?? ''} images={images} t={t} />
          {pin && <span className="chip pin">📌 <span className="chip-t">{pin}</span></span>}
          {target && (
            <span className="chip" title={placeText(target)}>
              <Icon name="project" size={12} /> <span className="chip-t">{placeText(target)}</span>
            </span>
          )}
          {/* Ticket 1087: the bash pill, shown by CSS while the box is in bash mode (data-shell, set by grow) */}
          {target && (target.kind === 'claude' || target.kind === 'codex') && (
            <span className="chip shellchip bashpill" title={t('composer.shellHint', { folder: target.cwd })}>
              {t('composer.bash')}
            </span>
          )}
          <span className="sp" />
          {/* v1a-10: model and effort for this session; a Codex switch resumes under a new id, so its tab follows. */}
          <Picker
            key={target?.id}
            core={core}
            session={target}
            connected={connected}
            disabledReason={watch ? t('machineUi.readOnlyReason') : target && (target.side_chat || sideChats.includes(target.id)) ? t('chat.side.locked') : undefined}
            sessions={sessions} // v2-3b
            onManage={() => openAgents()}
            onReplaced={(old, next) => {
              // Attached images and context chips go with the draft, in the same render: they are kept by session id.
              images.move(old, next.id);
              putRefs(next.id, takeRefs(old));
              follow(old, next.id, true);
            }}
            running={context?.type === 'unknown' ? undefined : context?.model}
            typed={!!target && !!drafts[target.id]}
          />
          {/* Look v18 A-O1: the mode chip, ring and Send wrap as one, so Send never sits alone on a second line. */}
          <span className="tail">
            <PermChip core={core} session={target} connected={connected && !watch} t={t} typed={!!target && !!drafts[target.id]} sideChat={!!target && (target.side_chat || sideChats.includes(target.id))} />
            <ContextRing value={context} t={t} onOpen={() => openInspector('context')} />
            {stopShows ? (
              <button className="send stop" aria-label={t('composer.stop')} title={t('composer.stopTitle')} onClick={() => stopAgent(target)}>
                <Icon name="square-fill" size={16} />
              </button>
            ) : (
              <button className="send" aria-label={t('composer.send')} onClick={(e) => {
                const box = e.currentTarget.closest('.cbox')!.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)')!;
                if (!answerCard(box)) void send(box, target);
              }} disabled={!target || watch || agentState(target) !== 'running' || !(drafts[target.id] || images.of(target.id).length || (refs.length && !bash) || pendingEnter[target.id] || (handoff && !(handoff.fork && (target.side_chat || sideChats.includes(target.id)))))}>
                <ChromeIcon name="arrow-up" size={16} />
              </button>
            )}
          </span>
        </div>
      </div>
      {/* v25-chat-calm (needs 144): the key hint only while a message waits in the list and the turn runs. */}
      {stopShows && !!queued && (
      <p className="chint" aria-label={t('composer.keys')}>
        <span><kbd className="kbd">⏎</kbd> {t(swap && plain ? 'composer.steerNow' : swap ? 'followup.hintQueue' : 'composer.hintSend')}</span>
        <span><kbd className="kbd">⇧⏎</kbd> {t('composer.hintNewline')}</span>
        {/* v25-sendkeys: both keys, from the key map so a rebound chord reads as bound. */}
        <span><kbd className="kbd">{label(bindings['composer.steerNow']?.[0] ?? 'Control+Enter', bindings)}</kbd> {t(swap ? 'followup.hintQueue' : 'composer.steerNow')}</span>
        <span><kbd className="kbd">{label(bindings['composer.backgroundSend']?.[0] ?? 'Meta+Enter', bindings)}</kbd> {t('composer.backgroundSend')}</span>
        <span><kbd className="kbd">Esc</kbd> {t('composer.hintStop')}</span>
      </p>
      )}
    </div>
  );
}

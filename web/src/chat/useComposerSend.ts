// Chat: the composer's send path (split out of App.tsx, needs 183).
import { STOP_RETURN_EVENT } from './stopped';
import { interruptTurn, logRow, syncPendingSteers, trackPendingSteer } from './interrupt';
import { errorNote, heldNote, notePlain, plainError, rawError, startOp, type Note } from '../errors';
import { useEffect, useRef, useState } from 'react';
import { CoreRefusal, CoreClient, hasRefusalCode, type Account } from '../api';
import { on as onMachine } from '../files/api';
import { sessionName } from '../Sidebar';
import { bracketedPaste } from '../Terminal';
import { inTurn } from '../terminal/keys';
import { getDraft, setDraft } from '../composer-drafts';
import { clearReviewStashFor } from './reviewStash';
import { agentState, status, type Session } from '../types';
import type { Pending as Handoff, Preview } from './HandoffChip';
import { agentName, HANDOFF_EVENT, REWIND_EVENT, sideContext, type HandoffPick } from './conversation';
import { show as paneShow } from '../pane/store';
import { lastAccount, likeNew } from '../NewSession';
import { useImages } from '../images/attach';
import { asks, blocked, forgetHeld, heldIds, holdText, refuseSecond, takeHeld } from './held';
import { claimSteer, copyOf, dropCopy, enqueue, finishSteer, markSent, nextRow, noteSteer, putBack, queueIds, queueOf, setPaused, takeAll, takeRow, taking, unclaimSteer, unsend, useQueues, waits, type Row } from './queued';
import { handoffOf, type useSideChats } from './useSideChats';
import { typedBox } from './typed';
import { pressedRefs, putRefs, refsOf, takeRefs, withRefs, type Ref } from './contextRefs';
import { leaving } from '../picker/fresh';
import { panelCommand, startsCommand } from './panelCommands';
import { ownCommand } from './ComposerMenu';
import { chipOffered, nativeCommand, openChip, openNative } from './slashCommands';
import type { T } from '../i18n';
import { coordinate } from '../lead/coordinator';
import { readTeam, useTeamNow } from '../lead/lead';

type Deps = {
  core: CoreClient;
  sessions: Session[];
  current: Session | null;
  ordered: Session[];
  images: ReturnType<typeof useImages>;
  handoffs: ReturnType<typeof useSideChats>['handoffs'];
  putHandoff: ReturnType<typeof useSideChats>['putHandoff'];
  patchHandoff: ReturnType<typeof useSideChats>['patchHandoff'];
  sideChats: string[];
  follow: (old: string, next: string, modelReplacement?: boolean) => void;
  open: (id: string) => void;
  addTab: (id: string) => void;
  accountsP: { current: Promise<Account[]> | null };
  readAccounts: () => Promise<Account[]>;
  t: T;
  setPaneNote: (note: Note) => void;
  connected: boolean;
  snapped: { current: boolean };
};

/** sessions.rs `current` and `key_gate`: refusals before any byte is written that pass once the screen settles. */
export const GATE = /^(screen not current, try again|a request you have not seen is pending: )/;

/** Ticket 1056: how long a sent row may go unseen in the transcript after the agent took it and went idle. */
const SENT_MS = 15_000;
/** Ticket 1056: at most one chat_page look a second for each sent row. */
const LOOK_MS = 1_000;
const seqOf = (s: Session) => (s as Session & { completion_seq?: number }).completion_seq ?? 0;
/** The box's message: in bash mode (data-shell) the leading "!" that grow took out of the text goes back in front. */
export const boxText = (el: HTMLTextAreaElement) => (el.closest('.cbox')?.hasAttribute('data-shell') ? '!' : '') + el.value;
/** The core's row of a send (the snapshot's send_log carries the queue too). */
/** The composer's send path: Enter (`send`, a handoff or a fork), Ctrl+Enter (`steerNow`), Cmd+Enter (`backgroundSend`)
 *  and Stop (`stopAgent`), with the per-session send state the composer shows (drafts, given-back text) and the queued rows' release (queued.ts),
 *  and the handoff and fork requests (HANDOFF_EVENT). */
export function useComposerSend({ core, sessions, current, ordered, images, handoffs, putHandoff, patchHandoff, sideChats, follow, open, addTab, accountsP, readAccounts, t, setPaneNote, connected, snapped }: Deps) {
  const team = useTeamNow();
  const isSide = (s: Session) => !!s.side_chat || sideChats.includes(s.id);
  /** A command goes out of a side chat alone, and the context of the main chat waits for the next words: before a command it would
   *  make plain text of it. Only with nothing attached and no other message on its way; every other message carries the context. */
  const goesAlone = (target: Session, text: string) =>
    isSide(target) && startsCommand(target.kind, text) && !images.of(target.id).length && !refsOf(target.id).length && status(target) !== 'working' && !queueOf(target.id)?.rows.length && !heldIds().includes(target.id);
  const forking = useRef(false);
  const latest = useRef(sessions); // the folder wait below reads snapshots that arrive while it waits
  const heldOffers = useRef(new Map<string, string>()); // a held first message's folder offer, for its release
  latest.current = sessions;
  const sentTo = useRef(new Set<string>()); // v25-quiet-chat: sessions this window has already sent a message to
  const sendingFork = useRef(new Set<string>());
  const [wake, setWake] = useState(0); // the held message and the queued rows are looked at again
  /** The message that was on its way has gone or was refused: one that was held behind it goes now, not at the next snapshot. */
  const landed = (id: string) => (sendingFork.current.delete(id), heldIds().includes(id) && setWake((n) => n + 1));
  const [pendingEnter, setPendingEnter] = useState<Record<string, boolean>>({});
  const [uncertainSend, setUncertainSend] = useState<Record<string, boolean>>({});
  const escBusy = useRef(false); // CHAT-STOP: one Esc per press; a Stop still in flight ignores the next press
  const [drafts, setDrafts] = useState<Record<string, boolean>>({}); // CHROME: which session's composer holds text (Send is disabled when empty)
  /** The composer was emptied by a send or a stash: its saved draft goes too (A8), before any box mounts again. */
  const noDraft = (id: string) => (clearReviewStashFor(id), setDraft(id, ''), setDrafts((d) => ({ ...d, [id]: false })));
  /** The composer grows with its text up to a cap (claude-feel-2 .cmp textarea max-height 220). `typed`: the change is the
   *  user's own typing (onInput), which keeps bash mode; any other write sets the mode from its own leading "!". `opens`:
   *  whether this typing may turn bash mode on (a "!" typed at the start; a pasted "!important" is text). */
  const grow = (el: HTMLTextAreaElement, typed = false, opens = true) => {
    // Ticket 1044: every path that puts text in the box calls grow. Ticket 1087: "!" opens Claude's bash mode and Codex
    // 0.161's shell mode; an ACP agent gets the text as a prompt and a shell box is a shell already, so neither shows it.
    // As in Claude Code, the "!" leaves the text and the box shows the mode (boxText puts it back for the send).
    const cbox = el.closest('.cbox');
    const bang = (el.dataset.kind === 'claude' || el.dataset.kind === 'codex') && el.value.startsWith('!') && opens;
    if (bang && !cbox?.hasAttribute('data-shell')) {
      const at = Math.max(0, el.selectionStart - 1);
      el.value = el.value.slice(1);
      el.setSelectionRange(at, at);
    }
    cbox?.toggleAttribute('data-shell', bang || (typed && !!cbox.hasAttribute('data-shell')));
    el.style.height = 'auto';
    // scrollHeight is a whole number but the box's own height is fractional (14.5px at 1.45): while the text fits, keep
    // the CSS height, or the composer shifts by 0.03px when a send resets it (ticket 599, v25-empty).
    if (el.scrollHeight > el.clientHeight) el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  };

  useEffect(() => {
    // A fork: a new session of the same agent, with the conversation up to `through` to hand over. A low-memory hold's note
    // offers Start anyway, the same fork past the hold; the composer's text is not touched either way.
    const fork = async (s: Session, through: string, anyway = false) => {
      const from = s.id;
      forking.current = true;
      try {
        const preview = (await core.handoffPreview(from, { through })) as Preview;
        const { model, effort } = s as Session & { model?: string | null; effort?: string | null };
        const startReq = startOp(
          {
            op: 'start',
            session: {
              kind: s.kind,
              project: s.cwd,
              resume: null,
              ...(s.account ? { account: s.account } : {}),
              ...(s.acp_agent ? { args: [s.acp_agent] } : {}),
              ...(s.kind === 'acp' && model ? { model } : {}),
              ...(s.kind === 'acp' && effort ? { effort } : {}),
            },
          },
          anyway,
        );
        const reply = (await core.request(onMachine(s.machine, startReq))) as { session: Session };
        putHandoff({ from, fromKind: s.kind, to: s.kind, ...(s.acp_agent ? { acp: s.acp_agent } : {}), preview, text: preview.text, error: null, fork: { id: reply.session.id, through } });
        open(reply.session.id);
      } catch (err) {
        setPaneNote(heldNote(t, err, agentName(s.kind, s.acp_agent), () => void fork(s, through, true)) ?? errorNote(t('err.note.notForked', { error: notePlain(t, err) }), err));
      } finally {
        forking.current = false;
      }
    };
    const on = async (e: Event) => {
      const { from, to, acp, through, pick } = (e as CustomEvent<{ from: string; to?: Handoff['to']; acp?: string; through?: string; pick?: HandoffPick }>).detail;
      const s = sessions.find((x) => x.id === from);
      if (!s || forking.current) return;
      if (through !== undefined) return void (await fork(s, through));
      if (!to || s.side_chat || sideChats.includes(from)) return;
      putHandoff({ from, fromKind: s.kind, fromAcp: s.acp_agent, to, acp, ...(pick?.model ? { model: pick.model } : {}), ...(pick?.effort ? { effort: pick.effort } : {}), preview: null, text: '', error: null });
      core.handoffPreview(from).then(
        (r) => patchHandoff(from, (h) => (h.to === to && h.acp === acp ? { ...h, preview: r as Preview, text: (r as Preview).text } : h)),
        (err) => patchHandoff(from, (h) => (h.to === to && h.acp === acp ? { ...h, error: t('err.note.handoffRead', { error: plainError(t, err) }), details: rawError(err) } : h)),
      );
    };
    window.addEventListener(HANDOFF_EVENT, on);
    return () => window.removeEventListener(HANDOFF_EVENT, on);
  }, [sessions, core, open, sideChats]);
  // Ticket 371 item 20: only the command; every choice and confirmation is the CLI's own, in the terminal this opens.
  const rewinding = useRef(false);
  useEffect(() => {
    const on = (e: Event) => {
      const s = sessions.find((x) => x.id === (e as CustomEvent<string>).detail);
      if (!s || s.kind !== 'claude' || status(s) !== 'idle' || rewinding.current) return;
      rewinding.current = true;
      paneShow(s.id, 'pty', true);
      core
        .request({ op: 'agent_prompt', id: s.id, text: '/rewind' })
        .catch((err) => setPaneNote(errorNote(t('chat.message.rewindFailed', { error: notePlain(t, err) }), err)))
        // shortcut: a double-click's second press lands after the reply and would type into the open picker; one second covers it, upgrade when the core reports an open picker.
        .finally(() => setTimeout(() => (rewinding.current = false), 1000));
    };
    window.addEventListener(REWIND_EVENT, on);
    return () => window.removeEventListener(REWIND_EVENT, on);
  }, [sessions, core, t, setPaneNote]);
  // b3a52151a keeps `sessions` when a snapshot is unchanged: a message the gate refused waits on the next snapshot itself
  // (look 1117 v13 N3). Only while one is held, so an idle composer does not draw on every snapshot.
  const [anySnap, setAnySnap] = useState(0);
  useEffect(() => core.onAnySnapshot(() => void (heldIds().length && setAnySnap((n) => n + 1))), [core]);
  // v25-quiet-chat: a held first message goes in once its session has nothing pending; a session that ended gives it back.
  useEffect(() => {
    for (const id of heldIds()) {
      const target = sessions.find((x) => x.id === id);
      // Nor while another message of it is on its way: `send` would refuse the text, which has left its place by then. Nor while
      // one stands in the agent's line without its Enter: the command would go into that line.
      if (target && target.state === 'running' && (blocked(target) || sendingFork.current.has(id) || pendingEnter[id])) continue;
      const going = target?.state === 'running';
      const text = takeHeld(id, going);
      if (!text) continue;
      if (going) {
        const el = document.createElement('textarea');
        el.value = text;
        void send(el, target, true);
      } else rowsToDraft(id, text);
    }
  }, [sessions, anySnap, wake]); // eslint-disable-line react-hooks/exhaustive-deps
  // Ticket 371 item 15: the queued rows. `sessions` is empty until the first snapshot, so a missing session only counts
  // as ended once one has arrived on this connection.
  const queues = useQueues();
  useEffect(() => {
    if (!connected || !snapped.current) return;
    let soonest = Infinity;
    for (const id of queueIds()) {
      const target = sessions.find((x) => x.id === id);
      if (!target || agentState(target) !== 'running') {
        const text = takeAll(id);
        if (text) rowsToDraft(id, text);
      } else if (!sendingFork.current.has(id)) {
        for (const r of queueOf(id)?.rows ?? []) if (r.sent) (lookAgain(), void watchSent(target, r));
        // Two windows read the same rows: taking one is a read and a write, so it runs under a lock both windows share,
        // or both could take the row and send it twice (seen in the nightly, 2026-11-16).
        const release = () => {
          if (leaving.has(id)) return LOOK_MS; // `send` would drop it: it moves along, or goes once the session stays
          const { row, retryIn } = nextRow(target);
          if (row) deliver(target, row);
          return retryIn;
        };
        if (navigator.locks) void navigator.locks.request('nunchiro.queued', release).then((retryIn) => retryIn && setTimeout(() => setWake((n) => n + 1), retryIn));
        else soonest = Math.min(soonest, release() ?? Infinity);
      }
    }
    if (soonest === Infinity) return;
    const timer = setTimeout(() => setWake((n) => n + 1), soonest);
    return () => clearTimeout(timer);
  }, [sessions, connected, queues, wake]); // eslint-disable-line react-hooks/exhaustive-deps
  /** Ticket 1056: a row sent into Claude's running turn leaves when the transcript shows it. When the core canceled or
   *  failed it, it is a plain row again, once. Written and still unseen after SENT_MS of idle, it leaves too: the agent
   *  has the words (a stopped Claude puts them back in its own box), and a row given back here could go in twice. */
  const watching = useRef(new Set<string>());
  const looked = useRef(new Map<string, number>());
  /** While a sent row waits, one look a second also when no snapshot comes: one timer, however many snapshots do. */
  const looker = useRef<ReturnType<typeof setTimeout>>(undefined);
  const lookAgain = () => void (looker.current ??= setTimeout(() => ((looker.current = undefined), setWake((n) => n + 1)), LOOK_MS + 50));
  const watchSent = async (s: Session, row: Row) => {
    const sent = row.sent;
    if (!sent) return;
    // Its Edit or Delete is on its way: that answer decides (ComposerWidget `takeBack`), not a snapshot quicker than it. Taken
    // already: the reply that marked this row came after it, and its words are the owner's again.
    const back = taking.get(sent.send);
    if (back) return void (back.took && dropCopy(sent.send));
    // A working Claude sends many snapshots: one chat_page per row a second, and a skipped look comes back by itself
    // (`lookAgain`), one skipped while the last is still out too (that look may have read the page before this snapshot's line).
    if (watching.current.has(row.id) || (looked.current.get(row.id) ?? 0) + LOOK_MS > Date.now()) return;
    looked.current.set(row.id, Date.now());
    watching.current.add(row.id);
    try {
      const count = await transcriptCount(s, row.text);
      if (copyOf(sent.send)?.row !== row.id) return; // it left meanwhile, and Undo may have brought the same line back
      if (count > (sent.base ?? 0)) return void takeRow(s.id, row.id);
      const status = logRow(s, sent.send)?.status;
      if (status === 'canceled' || status === 'failed') return unsend(s.id, row.id);
      // A row gone from the log (its cap, a core restart) went in or was dropped; it must not stay "sent" for good.
      if ((status === 'delivered' || status === undefined) && !s.attention.working && Date.now() - sent.at > SENT_MS) takeRow(s.id, row.id);
    } catch {
      /* the next snapshot looks again */
    } finally {
      watching.current.delete(row.id);
    }
  };
  /** User messages with this text on the newest chat page (a `queued_command` is projected as one, chat/mod.rs). */
  const transcriptCount = async (s: Session, text: string) => {
    const page = ((await core.request({ op: 'chat_page', id: s.id })) as { page?: { events?: { data?: Record<string, unknown> }[] } }).page;
    return (page?.events ?? []).filter(({ data }) => data?.kind === 'message' && data.role === 'user' && typeof data.text === 'string' && data.text.includes(text.trim())).length;
  };
  /** Words that go back to a session: first in its draft, any draft kept. A box showing that session is the draft's truth.
   *  A session that runs on under a new id (a model switch, a resume) has its draft there. Never the box a send started
   *  from: all tabs share one box, which may show another session by now. */
  const rowsToDraft = (old: string, text: string) => {
    if (!text) return;
    const id = latest.current.find((s) => s.state === 'running' && s.resumed_from?.includes(old))?.id ?? old;
    const box = document.querySelector<HTMLTextAreaElement>(`textarea[data-draft-for="${CSS.escape(id)}"]`);
    const kept = box ? boxText(box) : getDraft(id);
    // shortcut: the saved draft is capped at 100,000 characters (composer-drafts.ts), so words and a draft that together
    // pass it lose the draft's end. Upgrade to a second draft slot if a real report shows it.
    const merged = kept ? `${text}\n${kept}` : text;
    if (box) {
      box.value = merged;
      grow(box);
    }
    setDraft(id, merged);
    setDrafts((d) => ({ ...d, [id]: true }));
  };
  // v9-B-N2-S3-1: the message a Stop interrupted before any output comes back to an empty composer; a draft is never replaced.
  // `merge: true` (from Pause everything returning canceled ACP steer rows) prepends ahead of any live draft.
  useEffect(() => {
    const on = (e: Event) => {
      const { id, text, merge } = (e as CustomEvent<{ id: string; text: string; merge?: boolean }>).detail;
      if (merge) {
        e.preventDefault();
        rowsToDraft(id, text);
        return;
      }
      const box = document.querySelector<HTMLTextAreaElement>(`textarea[data-draft-for="${CSS.escape(id)}"]`);
      if (!(box ? box.value : getDraft(id))) rowsToDraft(id, text);
    };
    window.addEventListener(STOP_RETURN_EVENT, on);
    return () => window.removeEventListener(STOP_RETURN_EVENT, on);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps -- rowsToDraft reads refs only
  useEffect(() => syncPendingSteers(sessions), [sessions]);
  /** A row already out of storage goes in through a detached box: the live box belongs to whatever the user is typing. */
  const deliver = (target: Session, row: Row) => {
    const el = document.createElement('textarea');
    el.value = row.text;
    void send(el, target, true, row);
  };
  /** A row's own button, and Ctrl+Enter with an empty box: "Send now" breaks the running turn; "Send" is a normal send. */
  const pressRow = async (target: Session, rowId: string) => {
    if (leaving.has(target.id)) return; // before the row leaves the list: `send` sends nothing then, and the row moves along
    if (status(target) !== 'working') {
      if (asks(target) || sendingFork.current.has(target.id)) return; // the text would be taken as the answer
      const row = takeRow(target.id, rowId, target);
      if (row) deliver(target, row);
      return;
    }
    const row = claimSteer(target.id, rowId);
    if (!row) return;
    try {
      const base = target.kind === 'claude' ? await transcriptCount(target, row.text).catch(() => 0) : 0;
      const reply = (await core.request({ op: 'steer_now', id: target.id, text: row.text, seen: target.pending.map((d) => d.id) })) as { send?: { id?: string; status?: string } };
      // Stop's own delivery can fail and still reply Ok; then the text was never queued.
      if (reply?.send?.status === 'failed') throw new CoreRefusal('the interrupt did not go through');
      if (target.kind === 'acp' && reply?.send?.id && reply.send.status === 'queued') trackPendingSteer(target.id, reply.send.id, row.text);
      // Ticket 1056 (ticket 371 item 15's guard): Claude takes it at its next step, so the row stays, marked, until the
      // transcript shows it (`watchSent`).
      if (target.kind === 'claude' && reply?.send?.id) markSent(target.id, rowId, { send: reply.send.id, seq: seqOf(target), at: Date.now(), base });
      else finishSteer(target.id, rowId, target);
      noteSteer(target.id, row.text);
      if (panelCommand(target.kind, row.text)) paneShow(target.id, 'pty', true); // `send` does it for a row that goes in by itself
    } catch (e) {
      unclaimSteer(target.id, row);
      if (hasRefusalCode(e, 'no_interrupt')) return setPaneNote(t('composer.steerNoInterrupt'));
      // Only the core's before-writing refusals prove nothing was sent, so anything else is never retyped.
      if (!(e instanceof CoreRefusal) || hasRefusalCode(e, 'uncertain')) {
        takeRow(target.id, rowId);
        setPaused(target.id, true);
        setUncertainSend((p) => ({ ...p, [target.id]: true }));
      }
      setPaneNote(errorNote(t('composer.queue.notSent', { error: notePlain(t, e) }), e));
    }
  };
  /** CHAT-STOP: Stop and Esc are the existing key path (chat/interrupt.ts), one lone esc per press. */
  const stopAgent = (target: Session) => {
    if (escBusy.current) return;
    escBusy.current = true;
    void interruptTurn(core, target, rowsToDraft)
      .catch((e) => setPaneNote(errorNote(t('err.note.notStopped', { error: notePlain(t, e) }), e)))
      .finally(() => (escBusy.current = false));
  };
  /** The terminal where a command drew its panel. The side slot shows the one of the chat in front, so a side chat comes to the front
   *  (as DecisionCard `toTerminal`), also when its command waited for a startup question; not while the user types in another chat. */
  const showPanel = (target: Session) => {
    const at = document.activeElement;
    const typing = at instanceof HTMLTextAreaElement && !!at.value && at.dataset.draftFor !== target.id;
    if (isSide(target) && target.id !== current?.id && !typing && document.querySelector(`textarea[data-draft-for="${CSS.escape(target.id)}"]`)) open(target.id);
    paneShow(target.id, 'pty', true);
  };
  // `released`: the held first message going in after its dialog was answered (el is a detached box; the live box and its
  // draft belong to whatever the user typed since). `row`: the same for a queued row, which a refusal returns to the list.
  const send = async (el: HTMLTextAreaElement, target: Session | null, released = false, row?: Row) => {
    // v1b-05 (block): images are saved first (nothing is written to the PTY if one fails or every chip is removed
    // meanwhile), then each absolute path goes on its own line after the text, in chip order, in the same write.
    if (target && (sendingFork.current.has(target.id) || leaving.has(target.id))) return;
    const retry = !!target && !!pendingEnter[target.id];
    const chips = target && !released ? images.of(target.id) : []; // a released message carries no chips added since
    // A hand-off is for the box's next message: a released one (held, or a queued row) goes to its own session.
    const mine = released ? null : handoffOf(handoffs, target?.id);
    const alone = !!target && !!mine?.fork && !retry && goesAlone(target, boxText(el));
    const ho = alone ? null : mine;
    const moveLead = target && ho && !ho.fork && !isSide(target) && !target.machine && target.project !== team.home &&
      team.coordinators?.[target.project] === ho.from;
    if (ho && !ho.preview) return;
    // Ticket 533: to an agent a box with only spaces is an empty box; a shell or a TUI prompt may want the spaces.
    // In a side chat an empty box sends nothing either: a second quick Enter would send the context without words.
    if (!target || (!(target.kind === 'shell' ? el.value : el.value.trim()) && !chips.length && (!ho || (!!ho.fork && isSide(target))) && !retry && (row || released || !refsOf(target.id).length || boxText(el).startsWith('!'))) || chips.some((c) => c.saving)) return;
    // OD28-01f: a typed `/usage` (or an alias) sent with Enter opens Nunchiro's own view, as its menu row does,
    // and nothing reaches the agent, also while a first message waits; a project or user command or skill of that name
    // goes to the agent as typed. OD28-01g: `/model` and `/effort` open the session's chip for it; a
    // session without that chip sends them as before.
    const native = !ho && !row && !released && !retry && !chips.length && !refsOf(target.id).length ? nativeCommand(target.kind, boxText(el)) : null;
    const chip = native?.chip && chipOffered(target.id, native.chip) ? native.chip : null;
    if (native && (native.view || chip) && !ownCommand(target, native.name)) {
      el.value = '';
      el.style.height = '';
      noDraft(target.id);
      return chip ? openChip(target.id, chip) : openNative(native.view!);
    }
    // Look 1117 v13 N13-S2-3: while a permission waits, Send no longer denies it (Q7 point 3's redirect rejected the
    // Write by itself): the core holds the text until the card is answered, as behind a question.
    // One message waits at a time; a second stays in the box and the composer says why.
    if (!released && !ho && !retry && !sentTo.current.has(target.id) && blocked(target) && heldIds().includes(target.id)) return refuseSecond(target.id);
    if (ho?.fork || alone || retry) sendingFork.current.add(target.id);
    const pressed = refsOf(target.id); // a chip added while the images are saved is for the next message
    let saved: { paths: string[]; done: () => void } = { paths: [], done: () => {} };
    if (chips.length)
      try {
        saved = await images.save(target.id);
      } catch {
        if (ho?.fork || alone || retry) landed(target.id);
        return;
      }
    const typed = boxText(el);
    // Context chips go after the words; a bash command, a queued row or a released message carries none.
    const refs = !row && !released && !retry && !typed.startsWith('!') ? pressedRefs(target.id, pressed) : [];
    const clearRefs = () => void (refs.length && takeRefs(target.id, refs));
    // The Assistant's folders: the typed words when every change to the box was typing (typed.ts); a held message
    // keeps that offer for its release, never its image path lines.
    const offerText = released ? (heldOffers.current.get(target.id) ?? '') : !ho && !row && !retry && target.kind !== 'shell' && typedBox(el) ? typed : '';
    heldOffers.current.delete(target.id);
    const lead = refs.length ? withRefs(typed, refs) : target.kind === 'shell' ? typed : typed.replace(/\s+$/, '');
    const text = [lead, ...saved.paths].filter(Boolean).join('\n');
    // v1b-05 (end of block)
    // v25-quiet-chat (ticket 294 item 2): the first message to a session, while a dialog (trust, imports) is still asked, would be taken
    // as its answer. Later messages keep ticket 123's path (the composer sends with `seen`).
    // The text waits in the window (held.ts) until the session has nothing pending.
    if (!released && !ho && !retry && text && !sentTo.current.has(target.id) && blocked(target)) {
      sendingFork.current.delete(target.id);
      el.value = '';
      el.style.height = '';
      el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
      noDraft(target.id);
      clearRefs();
      saved.done();
      heldOffers.current.set(target.id, offerText);
      return holdText(target.id, text);
    }
    // v2-3b: this Enter carries the handoff: the core starts (or reuses) the other agent's session in this folder and
    // sends the handoff and the typed text there as one message; the tab follows it.
    if (ho && !ho.fork) {
      el.value = '';
      el.style.height = '';
      el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
      noDraft(target.id);
      clearRefs();
      patchHandoff(target.id, () => null); // a second Enter meanwhile finds no handoff (the core also starts one target only)
      try {
        const reply = (await core.request({ op: 'handoff_send', from: ho.from, to: ho.to, ...(ho.acp ? { acp_agent: ho.acp } : {}), ...(ho.model ? { model: ho.model } : {}), ...(ho.effort ? { effort: ho.effort } : {}), text: [ho.text, text].filter(Boolean).join('\n\n') })) as { session: Session };
        saved.done();
        follow(ho.from, reply.session.id);
        // The hand-off has succeeded. A failed choice must never restore its draft or offer to send it twice.
        const next = reply.session;
        if (moveLead && !next.machine && !next.side_chat && next.project === target.project) {
          void readTeam(core).then((fresh) => {
            if (fresh.coordinators?.[target.project] === ho.from) return coordinate(core, fresh, latest.current, next, t, setPaneNote);
          }, () => setPaneNote(t('lead.coord.failed')));
        }
      } catch (e) {
        rowsToDraft(target.id, typed);
        putRefs(target.id, refs);
        putHandoff({ ...ho, error: t('err.note.handoffSent', { error: plainError(t, e) }), details: rawError(e) });
      }
      return;
    }
    // Ticket 371 item 15: a plain send while the turn runs waits in the list, and behind any row still waiting its turn.
    const st = status(target);
    const waiting = queueOf(target.id);
    if (!released && !ho && !retry && target.kind !== 'shell' && (st === 'working' || (st === 'idle' && waiting?.rows.some((r) => !r.kept) && !waiting.paused))) {
      if (!text.trim()) return;
      if (!enqueue(target, text)) return setPaneNote(t('composer.queue.notSaved')); // the box and chips keep it
      el.value = '';
      el.style.height = '';
      el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
      noDraft(target.id);
      clearRefs();
      saved.done();
      return;
    }
    // A bracketed paste keeps multi-line text as one message; Enter is a separate, explicit submit.
    // Paste markers inside the text would end the bracketed paste early and run the rest as keys.
    let clean = text.replace(/\x1b\[20[01]~/g, '');
    // Cleared before the await: a cold tab's mode comes over the socket, and a second Enter or new typing must not meet the old text.
    el.value = '';
    el.style.height = '';
    el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
    if (!released) noDraft(target.id);
    clearRefs();
    // A command that opens a panel in the agent's own terminal (its model picker, settings, rewind…): the side slot shows
    // that terminal, where its choices are made.
    if (!ho && panelCommand(target.kind, text)) showPanel(target);
    const seen = target.pending.map((d) => d.id); // ticket 123: before the text, so a dialog drawn in the gap is unseen
    let acknowledged = false;
    try {
      // One turn for the words and their Enter: a key or Stop pressed before or after them stays before or after both.
      await inTurn(target.id, async () => {
        let outgoing = (await bracketedPaste(core, target.id)) ? `\x1b[200~${clean}\x1b[201~` : clean;
        if (ho?.fork) {
          patchHandoff(target.id, () => null);
          const preview = (await core.handoffPreview(ho.from, { through: ho.fork.through, ...((target.side_chat || sideChats.includes(target.id)) ? { last_five: true as const } : {}) })) as Preview;
          const handoff = ho.text === ho.preview?.text ? preview.text : ho.text;
          const context = handoff && (target.side_chat || sideChats.includes(target.id)) ? sideContext(handoff) : handoff; // B12
          clean = [context, clean].filter(Boolean).join('\n\n').replace(/\x1b\[20[01]~/g, '');
          outgoing = (await bracketedPaste(core, target.id)) ? `\x1b[200~${clean}\x1b[201~` : clean;
        }
        // A fork carries the other session's words before the user's: the project notes do not hear it as the user's.
        // The Assistant's folders (folder_grant.rs): only the words typed in this box, no paste, handoff or image path.
        // The message waits until the folders they name are in, as the core holds the seat meanwhile (at most ~35 s).
        if (offerText.includes('/')) await folderWait(core, target.id, offerText, () => latest.current);
        if (released && !row) forgetHeld(target.id);
        if (!retry || clean) await core.sendText(target.id, outgoing, seen, true, !!ho?.fork);
        acknowledged = true;
        sentTo.current.add(target.id);
        saved.done(); // v1b-05
        await new Promise((r) => setTimeout(r, 120));
        await core.sendKeys(target.id, ['enter'], seen, true);
      });
      setPendingEnter((p) => { const next = { ...p }; delete next[target.id]; return next; });
      if (!released) setUncertainSend((p) => (p[target.id] ? { ...p, [target.id]: false } : p)); // the user sent again: the note is answered
    } catch (error) {
      // v25-sendkeys: a write that may have landed partway says `uncertain:`; on anything else the core refuses before
      // writing. A lost answer (socket drop, timeout) proves neither way: given back below, marked as maybe sent.
      const unsure = error instanceof Error && hasRefusalCode(error, 'uncertain');
      const refused = error instanceof CoreRefusal && /; current line (?:not cleared:|could not be cleared:|cleared$)/.test(rawError(error));
      if (acknowledged && (ho?.fork || retry)) {
        setPendingEnter((p) => { const next = { ...p }; if (refused) next[target.id] = true; else delete next[target.id]; return next; });
        if (!refused) setUncertainSend((p) => ({ ...p, [target.id]: true }));
      }
      // v25-sendkeys: a write that may have landed partway says `uncertain:`; that text is never retyped. Any other
      // refusal wrote nothing, so the box may hold the text again.
      if (unsure || !(error instanceof CoreRefusal)) setUncertainSend((p) => ({ ...p, [target.id]: true }));
      // A queued row goes back to its list, not to the draft. After `uncertain:` it is never retyped.
      if (row) {
        const ended = error instanceof CoreRefusal && hasRefusalCode(error, 'agent_ended');
        if (unsure) setPaused(target.id, true);
        else if (ended || !putBack(target.id, row)) rowsToDraft(target.id, row.text);
        if (!unsure) setPaneNote(ended ? t('composer.agentEnded') : errorNote(t('composer.queue.notSent', { error: notePlain(t, error) }), error));
        return;
      }
      // Look 1117 v13 N3: a first message the core's gate refused before writing (a startup screen redrawn, its question
      // gone from one snapshot) waits again, held, instead of landing back in the box without a word.
      if (!acknowledged && !ho && !retry && (released || !sentTo.current.has(target.id)) && error instanceof CoreRefusal && GATE.test(rawError(error))) return (saved.done(), holdText(target.id, text));
      if (ho?.fork && !acknowledged) putHandoff(ho);
      // An ACK consumes the handoff and draft even when Enter is refused; retry only unsent input.
      const back = !unsure && !(acknowledged && (ho?.fork || retry));
      if (back) rowsToDraft(target.id, typed);
      // The chips come back with the words, also when only the Enter was refused.
      if (!acknowledged || back) putRefs(target.id, refs);
      // Ticket 286 (card C-20261106-03): the agent ended; the core wrote nothing and the text is back in the box.
      if (error instanceof CoreRefusal && hasRefusalCode(error, 'agent_ended')) setPaneNote(t('composer.agentEnded'));
    } finally {
      if (ho?.fork || alone || retry) landed(target.id);
    }
  };

  // v25-sendkeys: Ctrl+Enter. The core breaks the turn with the Stop key and enters the text once; a kind with no
  // turn to break refuses with `no_interrupt:` and leaves the queue as it was.
  // An empty box with rows waiting sends the top row, as its own button would.
  const steerNow = async (el: HTMLTextAreaElement, target: Session | null) => {
    if (!target || leaving.has(target.id) || (isSide(target) && sendingFork.current.has(target.id))) return; // as Enter: the message before is still on its way
    const chips = images.of(target.id);
    // Chips count as words, except in bash mode, where they never go.
    if (!el.value.trim() && !chips.length && (!refsOf(target.id).length || boxText(el).startsWith('!'))) {
      const top = queueOf(target.id)?.rows.find(waits);
      return top ? pressRow(target, top.id) : undefined;
    }
    // Ticket 1087: the images go with the words, as Enter's send does (v1b-05): saved first, each path on its own line.
    if (chips.some((c) => c.saving)) return;
    if (isSide(target) && handoffOf(handoffs, target.id) && !goesAlone(target, boxText(el))) return void send(el, target); // the context goes with it
    const pressed = refsOf(target.id);
    let saved: { paths: string[]; done: () => void } = { paths: [], done: () => {} };
    if (chips.length)
      try {
        saved = await images.save(target.id);
      } catch {
        return; // the chips stay and say why
      }
    const typed = boxText(el);
    // Context chips go after the words, as Enter's send does; a bash command carries none.
    const refs = typed.startsWith('!') ? [] : pressedRefs(target.id, pressed);
    const text = [withRefs(typed, refs), ...saved.paths].filter(Boolean).join('\n');
    el.value = '';
    el.style.height = '';
    el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
    noDraft(target.id);
    if (refs.length) takeRefs(target.id, refs);
    const marks = isSide(target) && !!handoffOf(handoffs, target.id); // on its way, as `send` marks it
    if (marks) sendingFork.current.add(target.id);
    try {
      const reply = (await core.request({ op: 'steer_now', id: target.id, text, seen: target.pending.map((d) => d.id) })) as { send?: { id?: string; status?: string } };
      if (target.kind === 'acp' && reply?.send?.id && reply.send.status === 'queued') trackPendingSteer(target.id, reply.send.id, text);
      saved.done();
      noteSteer(target.id, text);
      if (panelCommand(target.kind, text)) showPanel(target);
    } catch (e) {
      // A kind with no turn to break refuses before writing: the text goes back in the box (the chips stayed), where Enter queues it.
      if (hasRefusalCode(e, 'no_interrupt')) {
        rowsToDraft(target.id, typed);
        putRefs(target.id, refs);
        return setPaneNote(t('composer.steerNoInterrupt'));
      }
      // A write that failed after its bytes may have reached the agent says `uncertain:` and is never given back. Any other
      // failure is: a before-writing refusal sent nothing; a lost reply (socket drop, timeout; Q9 tt-J22-1) proves neither
      // way, so its text comes back marked as maybe sent.
      const unsure = hasRefusalCode(e, 'uncertain');
      if (!unsure) rowsToDraft(target.id, typed), putRefs(target.id, refs);
      else saved.done(); // maybe sent: its images are not offered again
      if (unsure || !(e instanceof CoreRefusal)) setUncertainSend((p) => ({ ...p, [target.id]: true }));
      setPaneNote(errorNote(t('composer.backgroundFailed', { error: notePlain(t, e) }), e));
    } finally {
      if (marks) landed(target.id);
    }
  };
  // v25-sendkeys: Cmd+Enter starts a session with this text in the agent and folder the New Session dialog would
  // prefill (the same `start` request and its checks) and stays on the current view; the tree shows it working.
  /** `held`: the held start's Start anyway, which sends the words and chips that were held, past the hold. The box, where
   *  they were given back, is left as it is. */
  const backgroundSend = async (el: HTMLTextAreaElement, box: Session | null, held?: { typed: string; refs: Ref[] }) => {
    const anyway = held !== undefined;
    const typed = held?.typed ?? boxText(el).trim();
    // The box's context chips go with the words (a bash command carries none), so none is left behind on this session.
    const refs = held?.refs ?? (box && !typed.startsWith('!') ? refsOf(box.id) : []);
    const text = withRefs(typed, refs);
    if (!text) return;
    const project = current?.project ?? ordered.find((s) => s.kind !== 'shell')?.project;
    if (!project) return setPaneNote(t('composer.backgroundFailed', { error: 'no project to start in' }));
    // New Session's own prefill: the agent last used in this folder, else Claude.
    const kind = [...ordered].reverse().find((s) => s.project === project && s.kind !== 'shell' && !s.machine)?.kind ?? 'claude';
    if (!anyway) {
      el.value = '';
      el.style.height = '';
      el.closest('.cbox')?.removeAttribute('data-shell'); // ticket 1044: the "!" cue ends with the text
      if (box) noDraft(box.id); // Q9 tt-J22-2: a reload must not bring the sent text back
      if (box && refs.length) takeRefs(box.id);
    }
    let started: Session | null = null;
    try {
      const accounts = (await (accountsP.current ?? readAccounts())).filter((a) => a.agent === kind);
      const account = accounts.length < 2 ? null : lastAccount(ordered, kind, project, accounts);
      const reply = (await core.request(
        startOp({ op: 'start', session: { kind, project, ...likeNew(current, ordered, kind, project), resume: null, ...(account ? { account } : {}) } }, anyway),
      )) as { session?: Session };
      if (!reply.session) throw new Error('the core started nothing');
      started = reply.session;
      addTab(started.id); // in the tree, the view stays
      await core.agentPrompt(started.id, text);
      setPaneNote(t('composer.backgroundSent', { name: sessionName(started) }));
    } catch (e) {
      // The session is up but its text is not: the text is not put back in the box, where a second Cmd+Enter would
      // start a second session with it.
      if (!started) {
        if (anyway) {
          // Start anyway took nothing out of the box, and pressed again it still carries the held text.
        } else if (box) rowsToDraft(box.id, typed), putRefs(box.id, refs);
        else (el.value = text), grow(el);
      } else setDraft(started.id, text); // the new session's box holds the text its prompt did not take
      // Held for low memory: the text is back in the box, and Start anyway sends that same text past the hold.
      setPaneNote((!started && heldNote(t, e, agentName(kind), () => void backgroundSend(el, box, { typed, refs }))) || errorNote(t('composer.backgroundFailed', { error: notePlain(t, e) }), e));
    }
  };
  return { pendingEnter, uncertainSend, pressRow, drafts, setDrafts, grow, stopAgent, send, steerNow, backgroundSend, rowsToDraft };
}

/** `folder_offer` for the owner's typed words; resolves once every folder it names is in `folders`, or after 35 s. */
async function folderWait(core: CoreClient, id: string, text: string, sessions: () => Session[]) {
  const reply = (await core.request({ op: 'folder_offer', id, text }).catch(() => null)) as { folders?: string[] } | null;
  const want = reply?.folders ?? [];
  const until = Date.now() + 35_000;
  while (want.length && Date.now() < until && !want.every((f) => sessions().find((s) => s.id === id)?.folders?.includes(f)))
    await new Promise((r) => setTimeout(r, 100));
}

// An opt-in setup interview for a first window: once one agent is signed in, the Landing offers a short chat in which the
// agent asks a few questions and recommends. It starts a normal session in Home. It never blocks sign-in and changes no
// setting: the prompt tells the agent to recommend only, and the offer never comes back after Skip or Start.
import { useEffect, useRef, useState } from 'react';
import type { AccountAgent, Account, AcpRow, CoreClient } from '../api';
import { firstPrompt, gated } from '../chat/landing';
import { holdText } from '../chat/held';
import { setDraft } from '../composer-drafts';
import { ErrorLine } from '../errors';
import type { T } from '../i18n';
import { quickStart, type QuickKind } from '../NewSession';
import { PINNED_ACP } from '../settings/accounts/providers';
import { ensureCheck, useAcpSigns } from '../settings/accounts/acpSignIn';
import { agentOff } from '../settings/agents/newDefaults';
import { checkOnOpen, useOwnChecksAside, withOwnChecks } from '../settings/accounts/ownCheck';
import type { Session } from '../types';
import { everStarted, SETTINGS_CLOSED } from './ever';

/** Sent as the interview's first message. It states the owner's boundary in the agent's own words: recommend, never change. */
export const INTERVIEW_PROMPT = `Help me set up Nunchiro. Interview me: ask 4 or 5 short questions, one at a time, and wait for my answer before the next one. Reply in the language I write in.
1. What I mainly use Nunchiro for: a coding workspace, or also everyday bots and routines.
2. The main project folder or folders I work in.
3. How I want approvals to work: ask before edits, or accept edits automatically.
4. Which optional features I care about: starter bot templates, linking a second Mac, macOS Hands.
When I have answered, give me a short list of recommendations. You only recommend. Never change permissions, approvals, settings.json or playbook.toml, and edit no file for this. For each choice that is mine to make, name the page: Settings > Projects for folders, Settings > Permissions & Approvals for approvals, Settings > Machines for a second Mac, Settings > macOS permissions for Hands. For bots, name the starter bot templates that fit and tell me to press Install on its card in Bots. One card installs one bot.`;

// 'done' is Skip, Start, or any session seen while no offer was open (see useInterviewSeen), so a user who works another way
// is never offered it when the sessions close. A window that has launched before (everStarted) is never offered it.
const KEY = 'nunchiro.firstrun.interview';
const read = () => {
  try {
    return localStorage.getItem(KEY);
  } catch {
    return null;
  }
};
const write = (v: 'done') => {
  try {
    localStorage.setItem(KEY, v);
  } catch {
    // Blocked storage: the offer shows again after a reload.
  }
};
const wanted = () => read() !== 'done' && !everStarted();

const ORDER: AccountAgent[] = ['claude', 'codex'];

/** Called by the always-mounted centre view: the Landing is not mounted while a tab is open, so only this sees that a
 *  session exists. From then on the offer is closed for good (an existing user whose storage was cleared, or one who
 *  started work another way, never sees it when the last tab closes). */
export function useInterviewSeen(sessionCount: number) {
  useEffect(() => {
    if (sessionCount > 0) write('done');
  }, [sessionCount]);
}

/** What the offer needs from the window. `home` is Home's folder: no project has to exist yet. */
export type Interview = { core: CoreClient; connected: boolean; sessions: Session[]; home: string; open: (id: string) => void };

/** The first signed-in agent, when the offer is still wanted and no session exists; else null. Reads the window's own
 *  sign-in checks (the ones Settings > Onboarding made), the added accounts and the approved ACP agents' sign-in state
 *  (signed in, or no sign-in probe at all; never one that says it is signed out). */
export function useInterviewOffer({ core, connected, sessions, home, open }: Interview) {
  const [on, setOn] = useState(wanted);
  const [listed, setListed] = useState<Account[]>([]);
  const [rows, setRows] = useState<AcpRow[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const locked = useRef(false); // `busy` is state: two clicks in one frame both see it false
  const checks = useOwnChecksAside();
  const look = on && connected && sessions.length === 0;
  useEffect(() => {
    if (!look) return;
    let live = true;
    // Sign-in happens outside the window (or in Settings), so everything is read again when the user comes back.
    const read = () => {
      core.firstRun().then((r) => live && checkOnOpen(core, r.agents.filter((a) => a.found).map((a) => a.agent)), () => {});
      core.accounts(true).then((r) => live && setListed(r.accounts), () => {});
      core.acpAgents().then((r) => live && setRows(r.acp), () => {});
    };
    read();
    window.addEventListener('focus', read);
    window.addEventListener(SETTINGS_CLOSED, read);
    return () => {
      live = false;
      window.removeEventListener('focus', read);
      window.removeEventListener(SETTINGS_CLOSED, read);
    };
  }, [core, look]);
  const usable = rows
    .filter((r) => r.acp && r.state === 'approved' && !r.refused && !!r.found_path && r.source !== 'service' && !agentOff(`acp:${r.name}`))
    .sort((a, b) => Number(b.name === PINNED_ACP) - Number(a.name === PINNED_ACP));
  useEffect(() => {
    if (look) for (const r of usable) ensureCheck(core, r);
  }, [core, look, usable.map((r) => r.name).join()]);
  const signs = useAcpSigns(usable.map((r) => r.name));
  const own = withOwnChecks(listed, checks);
  const acp = usable.find((r) => signs[r.name] === true || signs[r.name] === null);
  const agent: QuickKind | undefined = !look ? undefined : ORDER.find((a) => !agentOff(a) && own.some((x) => x.agent === a && x.signed_in === 'yes')) ?? (acp ? `acp:${acp.name}` : undefined);
  if (!agent || !home) return null;
  const finish = () => (write('done'), setOn(false));
  const start = async () => {
    if (locked.current) return;
    locked.current = true;
    setBusy(true);
    setError(null);
    try {
      // No `wait`: a start held for low memory is refused here with the core's own words (as the Landing's own start does),
      // never queued behind an offer that says nothing.
      const s = await quickStart(core, sessions, null, agent, home, false, false);
      if (!s) throw new Error('not started');
      write('done'); // the session exists: the offer is over, even when the prompt below fails
      try {
        await firstPrompt(core, s, INTERVIEW_PROMPT);
      } catch (e) {
        // A screen not settled yet (a trust question) holds the words; any other refusal puts them in the session's box.
        if (gated(e)) holdText(s.id, INTERVIEW_PROMPT);
        else setDraft(s.id, INTERVIEW_PROMPT);
      }
      setOn(false);
      open(s.id);
    } catch (e) {
      setError(e);
    } finally {
      locked.current = false;
      setBusy(false);
    }
  };
  return { start, skip: finish, busy, error };
}

export type Offer = NonNullable<ReturnType<typeof useInterviewOffer>>;

export function InterviewOffer({ t, offer }: { t: T; offer: Offer }) {
  const skip = useRef<HTMLButtonElement>(null);
  return (
    <div className="landing-setup" role="group" aria-label={t('firstrun.interview.group')}>
      <button type="button" className="btn p" disabled={offer.busy} onClick={offer.start}>
        {t('firstrun.interview.start')}
      </button>
      <p className="landing-setup-hint">{t('firstrun.interview.hint')}</p>
      <button
        type="button"
        ref={skip}
        className="btn q"
        disabled={offer.busy}
        onClick={() => {
          // The button goes away: focus moves to the Landing's own action instead of falling to the page.
          const next = skip.current?.closest('.landing')?.querySelector<HTMLButtonElement>(':scope > button');
          offer.skip();
          requestAnimationFrame(() => next?.focus());
        }}
      >
        {t('firstrun.interview.skip')}
      </button>
      {!!offer.error && <ErrorLine t={t} error={offer.error} />}
    </div>
  );
}

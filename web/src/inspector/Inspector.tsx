// The Session Inspector widget (session-inspector-final.html with the owner's 2026-12-12 amendments): one right-bar widget
// for the session in view. It replaced the Context widget (whose view lives on as the Context section). Top to bottom:
// its state and the reason, where it runs, Open in <editor>, project scripts, git (ref, PR, Commit, Changes), Lineage,
// Context, Tools and grants, Schedules; the person may hide and move all but the state (ChooseItems.tsx). No account usage bars: those live in the status bar. The composer's context ring asks
// for the Context section (open.ts). OD28-01e: a one-line target bar on top names the session shown (the split pane in
// focus, or a pin) and holds the pin and the wide-window switch (auto.ts).
import { useEffect, useRef, useState, type Dispatch, type ReactNode, type RefObject, type SetStateAction } from 'react';
import type { Boot, CoreClient } from '../api';
import { useSessionContext } from '../chat/ContextRing';
import { useTeamNow } from '../lead/lead';
import { contextHead, ContextWidget } from '../layout/ContextWidget';
import type { T } from '../tree/state';
import { sessionName } from '../sessionNames';
import { useFeatureSetting } from '../settings/useFeatureSetting';
import { Icon } from '../icons/Icon';
import { StrokeIcon } from '../settings/shell/NavIcon';
import type { Session } from '../types';
import { target, WIDE } from './auto';
import { ChooseItems, ITEMS_SETTING } from './ChooseItems';
import { useFloat } from './float';
import { known, readItems, type Item, type Stored } from './items';
import { Lineage } from './Lineage';
import { INSPECTOR_OPEN, takeSection } from './open';
import { Editor, GitBlock, LinkLimit, Location, ProjectScripts, useGit } from './Ops';
import { Ico, isLead, Who } from './Parts';
import { Section } from './Section';
import { StateLine } from './StateLine';
import { RestartHint, Schedules, ToolsSection } from './Tools';
import { useInspectorAuto, useInspectorDrawn, useInspectorPin, useSplitFocus } from './useAuto';
import './inspector.css';

function ContextSection({ core, session, t, open, setOpen }: { core: CoreClient; session: Session; t: T; open: boolean; setOpen: (o: boolean) => void }) {
  // One reading for the heading and the widget. The window's connection state is not known here: a read while disconnected
  // fails, and opening the section reads again.
  const value = useSessionContext(core, session, true, true, open);
  const known = value?.type === 'session_context' && value.window > 0 ? value : null;
  const head = known ? contextHead(t, known) : null;
  return (
    <Section id="context" title={t('inspector.context')} open={open} onToggle={setOpen} count={head?.text} countTone={head?.tone}>
      <ContextWidget core={core} session={session} value={value} t={t} />
    </Section>
  );
}

const basename = (p: string) => p.replace(/\/+$/, '').split('/').pop() || p;

/** The target bar: the session shown (its face or logo, `Name · project`), the pin (absent when a layout `inspector@<session>` pinned
 *  it: that pin is the layout's), and the wide-window switch. */
function Target({ session, sessions, branch, pin, own, setOwn, gone, side, t }: { /** On a side bar, so it can be drawn as the card (float.ts). */ side: boolean; session: Session | null; sessions: Session[]; branch?: string | null; pin?: string; own: string; setOwn: (v: string) => void; gone: boolean; t: T }) {
  const [auto, setAuto] = useInspectorAuto();
  const [float, setFloat] = useFloat();
  const on = !auto.off;
  const team = useTeamNow();
  const project = session?.project ? basename(session.project) : '';
  const where = `${project}${project && branch ? `/${branch}` : ''}`;
  const name = session ? sessionName(session) : gone ? t('inspector.target.gone') : '';
  const pinTip = own ? t('inspector.target.unpin') : t('inspector.target.pin', { name });
  const floatTip = t(float ? 'inspector.target.dock' : 'inspector.target.float');
  return (
    <div className="insp-target" role="group" aria-label={t('inspector.target.label')}>
      {session && <Who s={session} team={team} sessions={sessions} t={t} />}
      <span className="insp-grow insp-cut" data-insp-target="" data-tip-clip="" data-tip={where ? `${name} · ${where}` : name}>
        <b>{name}</b>
        {project && <span className="insp-dim"> · {project}</span>}
      </span>
      {!pin && (session || own) && (
        <button type="button" className="insp-tbtn" aria-pressed={!!own} aria-label={pinTip} data-tip={pinTip} onClick={() => setOwn(own ? '' : session!.id)}>
          <StrokeIcon name="lock" size={14} />
        </button>
      )}
      {side && (
        <button type="button" className="insp-tbtn" aria-pressed={float} aria-label={floatTip} data-tip={floatTip} onClick={() => setFloat(!float)}>
          <StrokeIcon name="pin" size={14} />
        </button>
      )}
      <button
        type="button"
        className="insp-tbtn insp-auto"
        aria-pressed={on}
        aria-label={t('inspector.target.auto')}
        data-tip={t('inspector.target.autoTip', { px: WIDE })}
        onClick={() => setAuto({ ...(on ? { off: true } : {}), ...(auto.dismissed ? { dismissed: true } : {}) })}
      >
        {t('inspector.target.autoShort')}
      </button>
    </div>
  );
}

/** `session` is the pinned session of a layout pin (`pin`), else the session in view; `pinned` resolves the Inspector's
 *  own 📌 the same way (App.tsx `pinned`); `current` is always the session in view. Unpinned, it follows the split pane in focus (auto.ts `target`). */
export function Inspector({ core, boot, session, current, sessions, pin, pinned, decide, side, t }: { side: boolean; core: CoreClient; boot: Boot; session: Session | null; current: Session | null; sessions: Session[]; pin?: string; pinned: (pin: string) => Session | null; decide: (id: string) => void; t: T }) {
  useInspectorDrawn();
  const [own, setOwn] = useInspectorPin();
  const focused = useSplitFocus();
  const pinId = pin ?? (own || undefined);
  const shown = target(pin ? session : own ? pinned(own) : null, pinId, focused, sessions, session);
  const bar = (s: Session | null, branch?: string | null) => <Target session={s} sessions={sessions} branch={branch} pin={pin} own={own} setOwn={setOwn} gone={!!pinId && !s} side={side} t={t} />;
  const [ctxOpen, setCtxOpen] = useState(false);
  const [choosing, setChoosing] = useState(false);
  const [asked, setAsked] = useState<Item[]>([]); // hidden items that the ring or the ready line asked for: shown while this Inspector is open
  const root = useRef<HTMLDivElement>(null);
  // The ring's ask: open Context and bring it into view, whether the widget mounted for it or was open already.
  useEffect(() => {
    const show = () => {
      const section = takeSection();
      if (!section) return;
      setChoosing(false);
      setAsked((was) => [...was, section]);
      if (section !== 'context') return;
      setCtxOpen(true);
      const before = document.activeElement;
      requestAnimationFrame(() => {
        // The frame can come late: a focus that moved in the Inspector since then stays.
        const now = document.activeElement;
        if (now !== before && root.current?.contains(now)) return;
        const head = root.current?.querySelector<HTMLElement>('[data-sec="context"] .insp-acc');
        head?.scrollIntoView({ block: 'nearest' });
        head?.focus({ preventScroll: true });
      });
    };
    show();
    window.addEventListener(INSPECTOR_OPEN, show);
    return () => window.removeEventListener(INSPECTOR_OPEN, show);
  }, []);
  if (!shown) {
    return (
      <div className="insp" ref={root}>
        {bar(null)}
        <p className="insp-note">{t('inspector.none')}</p>
      </div>
    );
  }
  return <Body key={shown.id} core={core} boot={boot} session={shown} sessions={sessions} t={t} root={root} ctxOpen={ctxOpen} setCtxOpen={setCtxOpen} bar={bar} elsewhere={shown.id !== current?.id} decide={decide} choosing={choosing} setChoosing={setChoosing} asked={asked} setAsked={setAsked} />;
}

function Body({ core, boot, session, sessions, t, root, ctxOpen, setCtxOpen, bar, elsewhere, decide, choosing, setChoosing, asked, setAsked }: { core: CoreClient; boot: Boot; session: Session; sessions: Session[]; t: T; root: RefObject<HTMLDivElement | null>; ctxOpen: boolean; setCtxOpen: (o: boolean) => void; bar: (s: Session, branch?: string | null) => ReactNode; elsewhere: boolean; decide: (id: string) => void; choosing: boolean; setChoosing: (on: boolean) => void; asked: Item[]; setAsked: Dispatch<SetStateAction<Item[]>> }) {
  const [git, refresh] = useGit(core, session);
  const agent = session.kind !== 'shell';
  const team = useTeamNow();
  const [stored, save] = useFeatureSetting(ITEMS_SETTING);
  const { order, off } = readItems(stored);
  const shows = (id: Item) => asked.includes(id) || !off.includes(id);
  /** An item that was asked for goes when the person hides it, not with every other change of the choice. */
  const choice = (v: Stored) => {
    const next = readItems(v).off;
    setAsked((was) => was.filter((id) => off.includes(id) || !next.includes(id)));
    save(v);
  };
  // An item hidden since stays in the page, so its draft and its running action live on; inspector.css draws it again when
  // it holds a refusal. One that was hidden before is not made at all.
  const made = useRef(new Set<Item>()).current;
  const items = order.filter(known);
  items.filter(shows).forEach((id) => made.add(id));
  const far = session.machine && <p className="insp-note insp-under">{t('inspector.farRows', { machine: session.machine })}</p>;
  const draw: Record<Item, () => ReactNode> = {
    folder: () => <Location session={session} sessions={sessions} team={team} elsewhere={elsewhere} t={t} />,
    editor: () => (
      <div className="insp-block">
        <Editor core={core} session={session} t={t} />
        <ProjectScripts core={core} session={session} t={t} />
        {!shows('git') && far}
      </div>
    ),
    git: () => (
      <div className="insp-block">
        <GitBlock core={core} boot={boot} session={session} git={git} refresh={refresh} t={t} />
        {far}
      </div>
    ),
    lineage: () => <Lineage core={core} session={session} sessions={sessions} team={team} t={t} />,
    context: () => agent && <ContextSection core={core} session={session} t={t} open={ctxOpen} setOpen={setCtxOpen} />,
    tools: () => agent && <ToolsSection core={core} session={session} t={t} />,
    schedules: () => <Schedules core={core} session={session} t={t} />,
  };
  const choose = useRef<HTMLButtonElement>(null);
  const done = () => (setChoosing(false), requestAnimationFrame(() => choose.current?.focus()));
  return (
    <div className="insp" ref={root} aria-label={t('shell.widget.inspector')}>
      {choosing && <ChooseItems stored={stored} save={choice} done={done} t={t} />}
      {/* Only not shown while choosing: a draft or a running action in it must not end. */}
      <div className="insp-all" hidden={choosing}>
        {bar(session, git?.branch ?? null)}
        <StateLine session={session} lead={isLead(team, sessions, session)} elsewhere={elsewhere} decide={decide} t={t} />
        <RestartHint core={core} session={session} t={t} />
        {!shows('folder') && <LinkLimit session={session} t={t} />}
        {items.map(
          (id) =>
            made.has(id) && (
              <div key={id} className="insp-part" data-item={id} data-off={!shows(id) || undefined}>
                {draw[id]()}
              </div>
            ),
        )}
        <button type="button" ref={choose} className="insp-line insp-add" onClick={() => setChoosing(true)}>
          <Ico>
            <Icon name="gear" size={14} />
          </Ico>
          {t('inspector.items')}
        </button>
      </div>
    </div>
  );
}

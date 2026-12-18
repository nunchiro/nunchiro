// The Session Inspector widget (session-inspector-final.html with the owner's 2026-12-12 amendments): one right-bar widget
// for the session in view. It replaced the Context widget (whose view lives on as the Context section). Top to bottom:
// where it runs (2+ machines only), Open in <editor>, project scripts, git (ref, PR, Commit, Changes), Skills / Plugins /
// MCP, Schedules, Lineage, Context. No account usage bars: those live in the status bar. The composer's context ring asks
// for the Context section (open.ts). OD28-01e: a one-line target bar on top names the session shown (the split pane in
// focus, or a pin) and holds the 📌 and the wide-window switch (auto.ts).
import { useEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import type { Boot, CoreClient } from '../api';
import { contextFillPercent, useSessionContext } from '../chat/ContextRing';
import { ContextWidget, count } from '../layout/ContextWidget';
import type { T } from '../tree/state';
import { sessionName } from '../sessionNames';
import type { Session } from '../types';
import { target, WIDE } from './auto';
import { Lineage } from './Lineage';
import { INSPECTOR_OPEN, takeSection } from './open';
import { Editor, GitBlock, Location, ProjectScripts, useGit } from './Ops';
import { Section } from './Section';
import { RestartHint, Schedules, ToolsSection } from './Tools';
import { useInspectorAuto, useInspectorDrawn, useInspectorPin, useSplitFocus } from './useAuto';
import './inspector.css';

function ContextSection({ core, session, t, open, setOpen }: { core: CoreClient; session: Session; t: T; open: boolean; setOpen: (o: boolean) => void }) {
  const value = useSessionContext(core, session, true, true);
  const known = value?.type === 'session_context' && value.window > 0 ? value : null;
  const head = known ? `${Math.round(contextFillPercent(known))}% · ${count(known.used)} / ${count(known.window)}` : undefined;
  return (
    <Section id="context" title={t('inspector.context')} open={open} onToggle={setOpen} count={head}>
      <ContextWidget core={core} session={session} t={t} />
    </Section>
  );
}

const basename = (p: string) => p.replace(/\/+$/, '').split('/').pop() || p;

/** The target bar: the session shown (`Name · project/branch`), 📌 (absent when a layout `inspector@<session>` pinned
 *  it: that pin is the layout's), and the wide-window switch. */
function Target({ session, branch, pin, own, setOwn, gone, t }: { session: Session | null; branch?: string | null; pin?: string; own: string; setOwn: (v: string) => void; gone: boolean; t: T }) {
  const [auto, setAuto] = useInspectorAuto();
  const on = !auto.off;
  const where = session?.project ? `${basename(session.project)}${branch ? `/${branch}` : ''}` : '';
  const name = session ? sessionName(session) : gone ? t('inspector.target.gone') : '';
  const pinTip = own ? t('inspector.target.unpin') : t('inspector.target.pin', { name });
  return (
    <div className="insp-target" role="group" aria-label={t('inspector.target.label')}>
      <span className="insp-grow insp-cut" data-insp-target="" data-tip-clip="" data-tip={where ? `${name} · ${where}` : name}>
        <b>{name}</b>
        {where && <span className="insp-dim"> · {where}</span>}
      </span>
      {!(pin && pin !== own) && (session || own) && (
        <button type="button" className="insp-tbtn" aria-pressed={!!own} aria-label={pinTip} data-tip={pinTip} onClick={() => setOwn(own ? '' : session!.id)}>
          📌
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
 *  own 📌 the same way (App.tsx `pinned`). Unpinned, it follows the split pane in focus (auto.ts `target`). */
export function Inspector({ core, boot, session, sessions, pin, pinned, t }: { core: CoreClient; boot: Boot; session: Session | null; sessions: Session[]; pin?: string; pinned: (pin: string) => Session | null; t: T }) {
  useInspectorDrawn();
  const [own, setOwn] = useInspectorPin();
  const focused = useSplitFocus();
  const pinId = pin ?? (own || undefined);
  const shown = target(pin ? session : own ? pinned(own) : null, pinId, focused, sessions, session);
  const bar = (s: Session | null, branch?: string | null) => <Target session={s} branch={branch} pin={pin} own={own} setOwn={setOwn} gone={!!pinId && !s} t={t} />;
  const [ctxOpen, setCtxOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  // The ring's ask: open Context and bring it into view, whether the widget mounted for it or was open already.
  useEffect(() => {
    const show = () => {
      if (takeSection() !== 'context') return;
      setCtxOpen(true);
      requestAnimationFrame(() => {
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
  return <Body key={shown.id} core={core} boot={boot} session={shown} sessions={sessions} t={t} root={root} ctxOpen={ctxOpen} setCtxOpen={setCtxOpen} bar={bar} />;
}

function Body({ core, boot, session, sessions, t, root, ctxOpen, setCtxOpen, bar }: { core: CoreClient; boot: Boot; session: Session; sessions: Session[]; t: T; root: RefObject<HTMLDivElement | null>; ctxOpen: boolean; setCtxOpen: (o: boolean) => void; bar: (s: Session, branch?: string | null) => ReactNode }) {
  const [git, refresh] = useGit(core, session);
  const agent = session.kind !== 'shell';
  return (
    <div className="insp" ref={root} aria-label={t('shell.widget.inspector')}>
      {bar(session, git?.branch ?? null)}
      <Location session={session} branch={git?.branch ?? null} t={t} />
      <div className="insp-block">
        <Editor core={core} session={session} t={t} />
        <ProjectScripts core={core} session={session} t={t} />
      </div>
      <div className="insp-block">
        <GitBlock core={core} boot={boot} session={session} git={git} refresh={refresh} t={t} />
      </div>
      <RestartHint core={core} session={session} t={t} />
      {agent && <ToolsSection core={core} session={session} t={t} />}
      <Schedules core={core} session={session} t={t} />
      <Lineage core={core} session={session} sessions={sessions} t={t} />
      {agent && <ContextSection core={core} session={session} t={t} open={ctxOpen} setOpen={setCtxOpen} />}
    </div>
  );
}

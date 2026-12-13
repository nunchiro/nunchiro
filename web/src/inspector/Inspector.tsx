// The Session Inspector widget (session-inspector-final.html with the owner's 2026-12-12 amendments): one right-bar widget
// for the session in view. It replaced the Context widget (whose view lives on as the Context section). Top to bottom:
// where it runs (2+ machines only), Open in <editor>, project scripts, git (ref, PR, Commit, Changes), Skills / Plugins /
// MCP, Schedules, Lineage, Context. No account usage bars: those live in the status bar. The composer's context ring asks
// for the Context section (open.ts).
import { useEffect, useRef, useState, type RefObject } from 'react';
import type { Boot, CoreClient } from '../api';
import { contextFillPercent, useSessionContext } from '../chat/ContextRing';
import { ContextWidget } from '../layout/ContextWidget';
import type { T } from '../tree/state';
import type { Session } from '../types';
import { Lineage } from './Lineage';
import { INSPECTOR_OPEN, takeSection } from './open';
import { Editor, GitBlock, Location, ProjectScripts, useGit } from './Ops';
import { Section } from './Section';
import { RestartHint, Schedules, ToolsSection } from './Tools';
import './inspector.css';

/** "201.5K", "1M": as the Context widget writes its counts. */
const count = (n: number) => (n >= 1_000_000 ? `${Math.round(n / 100_000) / 10}M` : n >= 1000 ? `${Math.round(n / 100) / 10}K` : String(n));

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

export function Inspector({ core, boot, session, sessions, t }: { core: CoreClient; boot: Boot; session: Session | null; sessions: Session[]; t: T }) {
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
  if (!session) {
    return (
      <div className="insp" ref={root}>
        <p className="insp-note">{t('inspector.none')}</p>
      </div>
    );
  }
  return <Body key={session.id} core={core} boot={boot} session={session} sessions={sessions} t={t} root={root} ctxOpen={ctxOpen} setCtxOpen={setCtxOpen} />;
}

function Body({ core, boot, session, sessions, t, root, ctxOpen, setCtxOpen }: { core: CoreClient; boot: Boot; session: Session; sessions: Session[]; t: T; root: RefObject<HTMLDivElement | null>; ctxOpen: boolean; setCtxOpen: (o: boolean) => void }) {
  const git = useGit(core, session);
  const agent = session.kind !== 'shell';
  return (
    <div className="insp" ref={root} aria-label={t('shell.widget.inspector')}>
      <Location session={session} branch={git?.branch ?? null} t={t} />
      <div className="insp-block">
        <Editor core={core} session={session} t={t} />
        <ProjectScripts core={core} session={session} t={t} />
      </div>
      <div className="insp-block">
        <GitBlock core={core} boot={boot} session={session} git={git} t={t} />
      </div>
      <RestartHint core={core} session={session} t={t} />
      {agent && <ToolsSection core={core} session={session} t={t} />}
      <Schedules core={core} session={session} t={t} />
      <Lineage core={core} session={session} sessions={sessions} t={t} />
      {agent && <ContextSection core={core} session={session} t={t} open={ctxOpen} setOpen={setCtxOpen} />}
    </div>
  );
}

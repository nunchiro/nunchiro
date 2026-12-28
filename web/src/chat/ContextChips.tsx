// Removable context chips above the composer's input (design "Variant D"): an attached file shows its file-type icon,
// an attached session its agent's logo. × takes the chip away; nothing is sent until the user sends.
import type { T } from '../i18n';
import { FileIcon } from '../files/FileIcon';
import { AgentLogo } from '../tree/AgentLogo';
import type { Session } from '../types';
import { dropRef, refKey, refLines, refName, useRefs } from './contextRefs';
import { AppIcon } from './symbols';

export function ContextChips({ session, sessions, t }: { session: Session; sessions: Session[]; t: T }) {
  const refs = useRefs(session.id);
  if (!refs.length) return null;
  return (
    <div className="cchips" role="group" aria-label={t('composer.context')}>
      {refs.map((r) => {
        const name = refName(r);
        const lines = refLines(r);
        const chipLabel = r.kind === 'app' && r.windowTitle ? r.windowTitle : name.slice(0, name.length - lines.length);
        const other = r.kind === 'session' ? sessions.find((s) => s.id === r.id) : undefined;
        return (
          <span key={refKey(r)} className={r.kind === 'quote' ? 'cchip said' : 'cchip'} data-ref={refKey(r)} title={r.kind === 'file' ? r.path + lines : r.kind === 'quote' ? r.text : name}>
            {r.kind === 'quote' ? <AgentLogo kind={session.kind} name={session.acp_agent ?? undefined} size={12} /> : r.kind === 'file' ? <FileIcon name={r.path} /> : r.kind === 'app' ? <AppIcon iconDataUrl={r.iconDataUrl} size={12} /> : other && other.kind !== 'shell' ? <AgentLogo kind={other.kind} name={other.acp_agent ?? undefined} size={12} /> : <span className="hash" aria-hidden="true">#</span>}
            <span className="cchip-t">{chipLabel}</span>
            {lines && <span className="cchip-n">{lines}</span>}
            <button type="button" className="cchip-x" aria-label={t('composer.removeRef', { name })} onClick={() => dropRef(session.id, refKey(r))}>
              ×
            </button>
          </span>
        );
      })}
    </div>
  );
}

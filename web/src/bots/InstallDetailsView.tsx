// Expandable verbatim consent preview shared by InstallSheet and InstallCard.
import { plain } from '../chat/pending';
import type { T } from '../i18n';
import type { InstallDetails } from './templateTypes';

export function InstallDetailsView({
  details,
  t,
  defaultOpen = false,
}: {
  details?: InstallDetails;
  t: T;
  defaultOpen?: boolean;
}) {
  if (!details) return null;
  const routines = details.routines ?? [];
  const triggers = details.triggers ?? [];
  const skills = details.skills ?? [];
  const hasSoul = Boolean(details.soul && details.soul.length > 0);
  if (!hasSoul && routines.length === 0 && triggers.length === 0 && skills.length === 0) {
    return null;
  }

  return (
    <details className="tpl-inspect" data-install-details open={defaultOpen || undefined}>
      <summary>{t('templates.inspect')}</summary>
      <div className="tpl-inspect-body">
        {hasSoul && (
          <div className="tpl-inspect-sec" data-install-detail="soul">
            <span className="tpl-label">{t('templates.inspect.soul')}</span>
            <pre className="tpl-pre">{details.soul}</pre>
          </div>
        )}
        {routines.length > 0 && (
          <div className="tpl-inspect-sec" data-install-detail="routines">
            <span className="tpl-label">{t('templates.inspect.routines')}</span>
            {routines.map((r, idx) => (
              <div key={`${r.label}-${idx}`} className="tpl-inspect-item">
                <div>
                  <b>{plain(r.label)}</b> · <span>{plain(r.when)}</span>
                </div>
                <pre className="tpl-pre">{r.task}</pre>
                {r.precheck && (
                  <code className="tpl-precheck">
                    {t('templates.precheck')} {plain(r.precheck)}
                  </code>
                )}
              </div>
            ))}
          </div>
        )}
        {triggers.length > 0 && (
          <div className="tpl-inspect-sec" data-install-detail="triggers">
            <span className="tpl-label">{t('templates.inspect.triggers')}</span>
            {triggers.map((tr, idx) => (
              <div key={`${tr.name}-${idx}`} className="tpl-inspect-item">
                <div>
                  <b>{plain(tr.name)}</b> ·{' '}
                  <span>
                    {[tr.on, tr.event, tr.repo, tr.label ? `label:${tr.label}` : '']
                      .filter(Boolean)
                      .join(' · ')}
                  </span>
                </div>
                <pre className="tpl-pre">{tr.task}</pre>
              </div>
            ))}
          </div>
        )}
        {skills.length > 0 && (
          <div className="tpl-inspect-sec" data-install-detail="skills">
            <span className="tpl-label">{t('templates.inspect.skills')}</span>
            {skills.map((s) => (
              <div key={s.name} className="tpl-inspect-item">
                <b>{plain(s.name)}</b>
                <pre className="tpl-pre">{s.content}</pre>
              </div>
            ))}
          </div>
        )}
      </div>
    </details>
  );
}

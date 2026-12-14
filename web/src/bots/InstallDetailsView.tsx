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
  const grants = details.grants;
  const grantMcp = grants?.mcp ?? [];
  const hasGrants = Boolean(grants?.home_connectors || grantMcp.length > 0 || grants?.native_mcp);
  const hasSoul = Boolean(details.soul && details.soul.length > 0);
  if (!hasSoul && !hasGrants && routines.length === 0 && triggers.length === 0 && skills.length === 0) {
    return null;
  }

  return (
    <details className="tpl-inspect" data-install-details open={defaultOpen || undefined}>
      <summary>{t('templates.inspect')}</summary>
      <div className="tpl-inspect-body">
        {hasGrants && grants && (
          <div className="tpl-inspect-sec" data-install-detail="grants">
            <span className="tpl-label">{t('templates.inspect.grants')}</span>
            {grants.home_connectors && (
              <div className="tpl-inspect-item" data-install-grant="home_connectors">
                <b>{t('templates.inspect.grants.homeConnectors')}</b>
              </div>
            )}
            {grantMcp.length > 0 && (
              <div className="tpl-inspect-item" data-install-grant="mcp">
                <b>{t('templates.inspect.grants.mcp')}</b>{' '}
                <span>{grantMcp.map((name) => plain(name)).join(', ')}</span>
              </div>
            )}
            {grants.native_mcp && (
              <div className="tpl-inspect-item" data-install-grant="native_mcp">
                <b>{t('templates.inspect.grants.nativeMcp')}</b>{' '}
                <span>
                  {grants.native_mcp === 'inherit'
                    ? t('templates.inspect.grants.nativeInherit')
                    : t('templates.inspect.grants.nativeOff')}
                </span>
              </div>
            )}
          </div>
        )}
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

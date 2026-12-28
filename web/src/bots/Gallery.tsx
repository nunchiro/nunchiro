// Declarative bot template gallery: lists shipped pure-data templates by category and opens InstallSheet.
import { useEffect, useLayoutEffect, useState, type KeyboardEvent } from 'react';
import type { CoreClient } from '../api';
import { ResizeFrame } from '../chrome/ResizeHandles';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { useTeam } from '../lead/lead';
import { SUBJECTS, type TemplateGroup, type TemplateInfo } from './templateTypes';
import { InstallSheet } from './InstallSheet';
import { bundledAvatarFor } from './s01Avatars';
import './bots.css';
import './templates.css';
import { useTrap } from '../useTrap';

type Filter = 'all' | TemplateGroup;
const FILTERS: readonly Filter[] = ['all', ...SUBJECTS];

type Props = {
  core: CoreClient;
  t: T;
  projects: string[];
  front: string | null;
  onClose: () => void;
};

export function Gallery({ core, t, projects: listed, front, onClose }: Props) {
  const team = useTeam(core, true);
  const projects = listed.filter((p) => p !== team.home);
  const [templates, setTemplates] = useState<TemplateInfo[] | null>(null);
  const [error, setError] = useState<unknown>('');
  const [filter, setFilter] = useState<Filter>('all');
  const [picked, setPicked] = useState<TemplateInfo | null>(null);
  const trap = useTrap();

  useEffect(() => {
    let cancelled = false;
    setError('');
    core
      .request({ op: 'bot_templates' })
      .then((reply) => {
        if (cancelled) return;
        const list = (reply as { templates?: TemplateInfo[] })?.templates ?? [];
        setTemplates(list);
      })
      .catch((err) => {
        if (!cancelled) setError(err);
      });
    return () => {
      cancelled = true;
    };
  }, [core]);

  // The list and the form share one scroll area: a form opens at its top, wherever the list was.
  useLayoutEffect(() => {
    if (picked) trap.ref.current?.scrollTo(0, 0);
  }, [picked]); // eslint-disable-line react-hooks/exhaustive-deps

  const onKeyDown = (e: KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      if (picked) setPicked(null);
      else onClose();
    }
  };

  const visible = (templates ?? []).filter((tpl) => filter === 'all' || tpl.group === filter);

  return (
    <div
      className="rmscrim"
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <ResizeFrame name="templates" min={{ w: 420, h: 300 }}>
        <div
          ref={trap.ref}
          tabIndex={-1}
          className="newbot tpl-modal"
          data-templates-gallery
          role="dialog"
          aria-modal="true"
          aria-label={t('templates.title')}
          onKeyDown={(e) => (onKeyDown(e), trap.onKeyDown(e))}
        >
          {picked ? (
            <InstallSheet
              core={core}
              t={t}
              template={picked}
              projects={projects}
              front={front}
              onBack={() => setPicked(null)}
              onClose={onClose}
            />
          ) : (
            <>
              <div className="tpl-head">
                <div>
                  <h2>{t('templates.title')}</h2>
                  {templates && <p className="tpl-subtitle">{t('templates.subtitle', { count: templates.length })}</p>}
                </div>
                <button type="button" className="nb-btn quiet" onClick={onClose}>
                  {t('templates.close')}
                </button>
              </div>
              <div className="tpl-filters" role="tablist" aria-label={t('templates.title')}>
                {FILTERS.map((g) => (
                  <button
                    key={g}
                    type="button"
                    role="tab"
                    className="tpl-filter"
                    data-template-group={g}
                    aria-selected={filter === g}
                    onClick={() => setFilter(g)}
                  >
                    {t(`templates.group.${g}`)}
                  </button>
                ))}
              </div>
              <ErrorLine t={t} error={error ? rawError(error) : ''} />
              {templates === null && !error ? (
                <p className="tpl-empty">{t('templates.loading')}</p>
              ) : visible.length === 0 ? (
                <p className="tpl-empty">{t('templates.empty')}</p>
              ) : (
                <div className="tpl-grid">
                  {visible.map((tpl) => {
                    const routines = tpl.parts.filter((p) => p.kind === 'routine').length;
                    const triggers = tpl.parts.filter((p) => p.kind === 'trigger').length;
                    const skills = tpl.parts.filter((p) => p.kind === 'skill').length;
                    return (
                      <div key={tpl.key} className="tpl-card" data-template-card={tpl.key}>
                        <div className="tpl-card-head">
                          {(() => {
                            const avatar = bundledAvatarFor(tpl.key);
                            return avatar ? (
                              <img className="tpl-card-avatar" src={avatar.src} alt={tpl.name} width={36} height={36} />
                            ) : null;
                          })()}
                          <b>{tpl.name}</b>
                          {SUBJECTS.includes(tpl.group) && <span className="tpl-badge">{t(`templates.group.${tpl.group}`)}</span>}
                        </div>
                        <p className="tpl-card-desc">{tpl.description}</p>
                        <div className="tpl-chips">
                          <span className="tpl-chip">
                            {t(tpl.reach.private ? 'templates.reach.privateOn' : 'templates.reach.privateOff')}
                          </span>
                          <span className="tpl-chip">
                            {t(
                              tpl.reach.web === 'sealed'
                                ? 'templates.reach.webSealed'
                                : tpl.reach.web === 'named'
                                  ? 'templates.reach.webNamed'
                                  : 'templates.reach.webNone',
                            )}
                          </span>
                          {skills > 0 && <span className="tpl-chip">{t('templates.part.skill')}</span>}
                          {routines > 0 && <span className="tpl-chip">{t('templates.part.routine')}</span>}
                          {triggers > 0 && <span className="tpl-chip">{t('templates.part.trigger')}</span>}
                        </div>
                        <div className="tpl-card-foot">
                          <button
                            type="button"
                            className="nb-btn primary"
                            data-template-pick={tpl.key}
                            onClick={() => setPicked(tpl)}
                          >
                            {t('templates.preview')}
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </>
          )}
        </div>
      </ResizeFrame>
    </div>
  );
}

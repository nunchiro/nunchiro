import { useEffect, useRef, useState } from 'react';
import { lineError } from '../errors';
import { composing } from '../keys';
import { PLAIN } from '../plainText';
import type { T } from './Board';
import type { Road } from './useRoad';
import { roadCardKey } from './useRoads';

const TITLE_MAX = 200; // matches ledger/road.rs

type AddRoad = Pick<Road, 'stages' | 'stage' | 'addIdea' | 'addPart'>;

type Props = {
  t: T;
  project: string;
  projectLabel: string;
  projects?: { path: string; name: string }[];
  allView?: boolean;
  scopeKey: string;
  road: AddRoad;
  onProjectChange?: (project: string) => void;
  onAdded: (key: string | null) => void;
  onClose: () => void;
};

/** Inline "+ Card" bar for a project with a roadmap: the user chooses the stage or live parent task. */
export function RoadAddCard({ t, project, projectLabel, projects, allView, scopeKey, road, onProjectChange, onAdded, onClose }: Props) {
  const [title, setTitle] = useState('');
  const [choosing, setChoosing] = useState(false);
  const draft = title.trim();
  const children = useRef(new Map<string, string>());
  const [stage, setStage] = useState(() => road.stage?.name ?? road.stages[0]?.name ?? '');
  const parents = road.stages.flatMap((s) =>
    s.cards.filter((e) => e.state === 'open' && e.card.id.startsWith('t')).map((e) => ({
      id: e.card.id,
      title: e.card.title,
      stage: s.name,
    })),
  );
  const [parent, setParent] = useState(() => parents[0]?.id ?? '');
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const scopeRef = useRef(scopeKey);
  scopeRef.current = scopeKey;
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  useEffect(() => {
    if (!road.stages.some((s) => s.name === stage)) setStage(road.stage?.name ?? road.stages[0]?.name ?? '');
  }, [road.stages, road.stage, stage, project]);
  useEffect(() => {
    if (!parents.some((p) => p.id === parent)) setParent(parents[0]?.id ?? '');
  }, [parents, parent, project]);

  const validTitle = () => {
    if (!draft || [...draft].length > TITLE_MAX) {
      setError(t('board.road.new.errTitle'));
      input.current?.focus();
      return false;
    }
    setError('');
    return true;
  };

  const putInStage = async () => {
    if (busy || !stage || !validTitle()) return;
    const startScope = scopeRef.current;
    const targetProject = project;
    const targetAll = !!allView;
    const targetDraft = draft;
    const targetStage = stage;
    setBusy(true);
    setError('');
    try {
      const added = await road.addIdea(targetDraft, targetStage, t('board.road.new.added', { title: targetDraft, stage: targetStage }));
      if (!added || !alive.current) return;
      if (scopeRef.current !== startScope) {
        setChoosing(false);
        setTitle('');
        return;
      }
      if (added.id) onAdded(roadCardKey(added.id, targetAll ? targetProject : null));
      onClose();
    } catch (e) {
      if (alive.current) setError(lineError(t, e));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  const addAsPart = async () => {
    const target = parents.find((p) => p.id === parent);
    if (busy || !validTitle()) return;
    if (!target) return setError(t('board.road.new.errNoParent'));
    const startScope = scopeRef.current;
    const label = t('board.road.new.partAdded', { title: draft, parent: target.title });
    setBusy(true);
    setError('');
    try {
      await road.addPart(draft, target.id, target.stage, label, children.current);
      onAdded(null);
      if (!alive.current) return;
      if (scopeRef.current !== startScope) {
        setChoosing(false);
        setTitle('');
        return;
      }
      onClose();
    } catch (e) {
      onAdded(null);
      if (alive.current) setError(lineError(t, e));
    } finally {
      if (alive.current) setBusy(false);
    }
  };

  return (
    <div
      className="road-add"
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || composing(e.nativeEvent)) return;
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }}
    >
      <form
        className="road-say"
        onSubmit={(e) => {
          e.preventDefault();
          if (validTitle()) setChoosing(true);
        }}
      >
        <span className="road-add-proj" title={project}>{projectLabel}</span>
        <input
          {...PLAIN}
          ref={input}
          autoFocus
          aria-label={t('board.road.new.label')}
          placeholder={t('board.road.new.placeholder')}
          value={title}
          readOnly={busy}
          onChange={(e) => (setTitle(e.target.value), setError(''))}
        />
        <button type="submit" className="bdbtn" disabled={busy}>
          {t('board.road.new.add')}
        </button>
      </form>
      {choosing && (
        <div className="road-prop" role="group" aria-label={draft}>
          <p><b>{draft}</b></p>
          <div className="road-prop-row">
            {projects && projects.length > 1 && onProjectChange ? (
              <label>
                <span>{t('board.watch.row.project')}</span>
                <select className="bdbtn" aria-label={t('board.watch.row.project')} value={project} disabled={busy} onChange={(e) => onProjectChange(e.target.value)}>
                  {projects.map((p) => (
                    <option key={p.path} value={p.path}>{p.name}</option>
                  ))}
                </select>
              </label>
            ) : (
              <span className="road-prop-proj">
                <span>{t('board.watch.row.project')}</span>
                <b>{projectLabel}</b>
              </span>
            )}
            <label>
              <span>{t('board.road.new.stage')}</span>
              <select className="bdbtn" aria-label={t('board.road.new.stage')} value={stage} disabled={busy} onChange={(e) => setStage(e.target.value)}>
                {road.stages.map((s) => (
                  <option key={s.name} value={s.name}>{s.name}</option>
                ))}
              </select>
            </label>
            <button type="button" className="btn badd-primary" disabled={busy || !stage} onClick={() => void putInStage()}>
              {t('board.road.new.put')}
            </button>
          </div>
          <div className="road-prop-row">
            {parents.length > 0 ? (
              <>
                <label>
                  <span>{t('board.road.new.parent')}</span>
                  <select className="bdbtn" aria-label={t('board.road.new.parent')} value={parent} disabled={busy} onChange={(e) => setParent(e.target.value)}>
                    {parents.map((p) => (
                      <option key={p.id} value={p.id}>{p.title}</option>
                    ))}
                  </select>
                </label>
                <button type="button" className="bdbtn" disabled={busy || !parent} onClick={() => void addAsPart()}>
                  {t('board.road.new.part')}
                </button>
              </>
            ) : (
              <span className="dim">{t('board.road.new.partNote')}</span>
            )}
            <button type="button" className="bdbtn" disabled={busy} onClick={onClose}>
              {t('board.road.new.leave')}
            </button>
          </div>
        </div>
      )}
      {error && <p className="berr" role="alert">{error}</p>}
    </div>
  );
}

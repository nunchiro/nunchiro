// Per-bot local skills card: lists attached skills, supports reversible move-from-global or copy
// attach from whitelisted local skill roots, removal, and global restore.
import { useCallback, useEffect, useState } from 'react';
import type { CoreClient } from '../api';
import { ErrorLine, rawError } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import {
  attachLocalSkill,
  listBotSkills,
  removeBotSkill,
  restoreGlobalSkill,
  scanLocalSkills,
  type AttachedBotSkill,
  type Bot,
  type DisabledGlobalSkill,
  type LocalSkillCandidate,
  type LocalSkillSource,
  type SkillAttachMode,
} from './bots';

const DEFAULT_MAX_SKILLS = 12;

function formatKb(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  return `${kb >= 10 ? Math.round(kb) : kb.toFixed(1)} KB`;
}

function sourceLabel(t: T, source: LocalSkillSource): string {
  switch (source) {
    case 'agents':
      return t('bots.skills.source.agents');
    case 'claude':
      return t('bots.skills.source.claude');
    case 'codex':
      return t('bots.skills.source.codex');
    case 'nunchiro':
      return t('bots.skills.source.nunchiro');
  }
}

export function BotSkills({ core, t, bot }: { core: CoreClient; t: T; bot: Bot }) {
  const [skills, setSkills] = useState<AttachedBotSkill[] | null>(null);
  const [disabledGlobals, setDisabledGlobals] = useState<DisabledGlobalSkill[]>([]);
  const [maxSkills, setMaxSkills] = useState(DEFAULT_MAX_SKILLS);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [candidates, setCandidates] = useState<LocalSkillCandidate[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [scanError, setScanError] = useState<unknown>('');
  const [candModes, setCandModes] = useState<Record<string, SkillAttachMode>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');
  const [notice, setNotice] = useState('');

  const loadAttached = useCallback(async () => {
    try {
      const reply = await listBotSkills(core, bot.id);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      setDisabledGlobals(reply.disabled_globals ?? []);
      setError('');
    } catch (err) {
      setError(err);
      setSkills((prev) => prev ?? []);
    }
  }, [core, bot.id]);

  const loadScan = useCallback(async () => {
    setScanning(true);
    setScanError('');
    try {
      const reply = await scanLocalSkills(core, bot.id);
      setCandidates(reply.skills);
      if (reply.disabled_globals) setDisabledGlobals(reply.disabled_globals);
      setScanError('');
    } catch (err) {
      setScanError(err);
    } finally {
      setScanning(false);
    }
  }, [core, bot.id]);

  useEffect(() => {
    setSkills(null);
    setDisabledGlobals([]);
    setCandidates(null);
    setCandModes({});
    setPickerOpen(false);
    setError('');
    setScanError('');
    setNotice('');
    void loadAttached();
  }, [bot.id, loadAttached]);

  const togglePicker = () => {
    const next = !pickerOpen;
    setPickerOpen(next);
    setNotice('');
    if (next) void loadScan();
  };

  const effectiveMode = (cand: LocalSkillCandidate): SkillAttachMode => {
    if (cand.extra_files_count > 0) return 'copy';
    return candModes[`${cand.source_kind}:${cand.name}`] ?? 'move_global';
  };

  const handleAttach = async (cand: LocalSkillCandidate) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const chosenMode = effectiveMode(cand);
      const reply = await attachLocalSkill(core, bot.id, cand.source_kind, cand.name, chosenMode);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      setDisabledGlobals(reply.disabled_globals ?? []);
      await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRemove = async (name: string, restoreGlobal: boolean) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const reply = await removeBotSkill(core, bot.id, name, restoreGlobal);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      setDisabledGlobals(reply.disabled_globals ?? []);
      if (pickerOpen) await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async (sourceKind: LocalSkillSource, name: string) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const reply = await restoreGlobalSkill(core, sourceKind, name, bot.id);
      if (reply.skills) setSkills(reply.skills);
      else await loadAttached();
      if (reply.disabled_globals) setDisabledGlobals(reply.disabled_globals);
      setNotice(t('bots.skills.restored', { name, path: reply.restored_path }));
      if (pickerOpen) await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const attachedCount = skills?.length ?? 0;
  const atCap = attachedCount >= maxSkills;
  const shownOnAttached = new Set(
    (skills ?? [])
      .filter((s) => s.can_restore_global && s.moved_from)
      .map((s) => `${s.moved_from}:${s.name}`),
  );
  const remainingDisabledGlobals = disabledGlobals.filter(
    (b) => !shownOnAttached.has(`${b.source_kind}:${b.name}`),
  );
  const displayError = error || scanError;

  return (
    <section className="bot-card bot-skills" data-bot-skills aria-label={t('bots.skills.title')}>
      <header>
        {t('bots.skills.title')}{' '}
        <small>{t('bots.skills.count', { n: attachedCount, max: maxSkills })}</small>
        <span className="sp" />
        <button
          type="button"
          className="btn withicon"
          data-bot-skills-add
          aria-expanded={pickerOpen}
          onClick={togglePicker}
        >
          <Icon name="plus" size={12} />
          {t('bots.skills.add')}
        </button>
      </header>

      <ErrorLine t={t} error={displayError ? rawError(displayError) : ''} />
      {notice && (
        <div className="bot-skills-notice" role="status" data-bot-skills-notice>
          {notice}
        </div>
      )}

      {skills === null ? (
        <span className="bot-skills-empty dim">{t('bots.skills.loading')}</span>
      ) : skills.length === 0 ? (
        <span className="bot-skills-empty dim">{t('bots.skills.empty')}</span>
      ) : (
        <div className="bot-skills-list" data-bot-skills-list>
          {skills.map((skill) => (
            <div className="bot-skill-row" key={skill.name} data-bot-skill={skill.name}>
              <div className="bot-skill-info">
                <div className="bot-skill-top">
                  <b className="bot-skill-name">{skill.name}</b>
                  <span className="dim">{formatKb(skill.bytes)}</span>
                  {skill.moved_from && (
                    <span className="bot-skill-badge" data-moved-from={skill.moved_from}>
                      {t('bots.skills.movedBadge')}
                    </span>
                  )}
                </div>
                {skill.description && <span className="bot-skill-desc dim">{skill.description}</span>}
              </div>
              <div className="bot-skill-acts">
                {skill.can_restore_global && skill.moved_from && (
                  <>
                    <button
                      type="button"
                      className="btn"
                      data-bot-skill-restore={skill.name}
                      aria-label={t('bots.skills.restoreAria', { name: skill.name })}
                      disabled={busy}
                      onClick={() => void handleRestore(skill.moved_from!, skill.name)}
                    >
                      {t('bots.skills.restore')}
                    </button>
                    <button
                      type="button"
                      className="btn"
                      data-bot-skill-remove-restore={skill.name}
                      aria-label={t('bots.skills.removeRestoreAria', { name: skill.name })}
                      disabled={busy}
                      onClick={() => void handleRemove(skill.name, true)}
                    >
                      {t('bots.skills.removeAndRestore')}
                    </button>
                  </>
                )}
                <button
                  type="button"
                  className="btn"
                  data-bot-skill-remove={skill.name}
                  aria-label={t('bots.skills.removeAria', { name: skill.name })}
                  disabled={busy}
                  onClick={() => void handleRemove(skill.name, false)}
                >
                  {t('bots.skills.remove')}
                </button>
              </div>
            </div>
          ))}
        </div>
      )}

      {remainingDisabledGlobals.length > 0 && (
        <div className="bot-skills-disabled" data-bot-skills-disabled-globals>
          <div className="bot-skills-disabled-head">
            <b>{t('bots.skills.disabledTitle')}</b>
            <span className="dim">{t('bots.skills.disabledHint')}</span>
          </div>
          <div className="bot-skills-list">
            {remainingDisabledGlobals.map((backup) => {
              const key = `${backup.source_kind}:${backup.name}`;
              return (
                <div className="bot-skill-row" key={key} data-disabled-global={key}>
                  <div className="bot-skill-info">
                    <div className="bot-skill-top">
                      <b className="bot-skill-name">{backup.name}</b>
                      <span className="bot-skill-source" data-source={backup.source_kind}>
                        {sourceLabel(t, backup.source_kind)}
                      </span>
                    </div>
                    <span className="bot-skill-desc dim">{backup.display_path}</span>
                  </div>
                  <div className="bot-skill-acts">
                    <button
                      type="button"
                      className="btn"
                      data-disabled-global-restore={key}
                      aria-label={t('bots.skills.restoreAria', { name: backup.name })}
                      disabled={busy}
                      onClick={() => void handleRestore(backup.source_kind, backup.name)}
                    >
                      {t('bots.skills.restore')}
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {pickerOpen && (
        <div className="bot-skills-picker" data-bot-skills-picker>
          <div className="bot-skills-picker-head">
            <b>{t('bots.skills.pickerTitle')}</b>
            <span className="sp" />
            <button type="button" className="btn" disabled={scanning || busy} onClick={() => void loadScan()}>
              {t('bots.skills.refresh')}
            </button>
            <button type="button" className="btn" onClick={() => setPickerOpen(false)}>
              {t('bots.skills.close')}
            </button>
          </div>

          {atCap && (
            <div className="bot-skills-cap dim" role="status">
              {t('bots.skills.capReached', { max: maxSkills })}
            </div>
          )}

          {scanning && candidates === null ? (
            <span className="bot-skills-empty dim">{t('bots.skills.scanning')}</span>
          ) : scanError ? null : !candidates || candidates.length === 0 ? (
            <span className="bot-skills-empty dim">{t('bots.skills.noneFound')}</span>
          ) : (
            <div className="bot-skills-candidates">
              {candidates.map((cand) => {
                const key = `${cand.source_kind}:${cand.name}`;
                const ineligible = Boolean(cand.ineligible_reason);
                const isMultiFile = cand.extra_files_count > 0;
                const chosenMode = effectiveMode(cand);
                return (
                  <div
                    className="bot-skill-cand"
                    key={key}
                    data-local-skill={key}
                    data-ineligible={ineligible || undefined}
                    data-multifile={isMultiFile || undefined}
                  >
                    <div className="bot-skill-info">
                      <div className="bot-skill-top">
                        <b className="bot-skill-name">{cand.name}</b>
                        <span className="bot-skill-source" data-source={cand.source_kind}>
                          {sourceLabel(t, cand.source_kind)}
                        </span>
                        <span className="dim">{formatKb(cand.bytes)}</span>
                        {cand.is_symlink && <span className="dim">{t('bots.skills.symlink')}</span>}
                      </div>
                      {cand.description && <span className="bot-skill-desc dim">{cand.description}</span>}
                      {cand.ineligible_reason && (
                        <span className="bot-skill-reason dim" data-ineligible-reason>
                          {cand.ineligible_reason}
                        </span>
                      )}
                      {!ineligible && isMultiFile && (
                        <span className="bot-skill-multifile dim" data-multifile-note>
                          {cand.extra_files_count === 1
                            ? t('bots.skills.multiFileOne')
                            : t('bots.skills.multiFileMany', { n: cand.extra_files_count })}
                        </span>
                      )}
                      {!ineligible && !cand.already_attached && (
                        <div
                          className="bot-skill-cand-modes"
                          role="radiogroup"
                          aria-label={t('bots.skills.modeForSkill', { name: cand.name })}
                        >
                          <label
                            className="bot-skill-mode-opt"
                            data-mode="move_global"
                            data-selected={chosenMode === 'move_global' || undefined}
                            data-disabled={isMultiFile || undefined}
                          >
                            <input
                              type="radio"
                              name={`bot-skill-mode-${bot.id}-${key}`}
                              value="move_global"
                              checked={chosenMode === 'move_global'}
                              disabled={busy || isMultiFile}
                              onChange={() => setCandModes((m) => ({ ...m, [key]: 'move_global' }))}
                            />
                            <span>{t('bots.skills.modeMove')}</span>
                          </label>
                          <label
                            className="bot-skill-mode-opt"
                            data-mode="copy"
                            data-selected={chosenMode === 'copy' || undefined}
                          >
                            <input
                              type="radio"
                              name={`bot-skill-mode-${bot.id}-${key}`}
                              value="copy"
                              checked={chosenMode === 'copy'}
                              disabled={busy}
                              onChange={() => setCandModes((m) => ({ ...m, [key]: 'copy' }))}
                            />
                            <span>{t('bots.skills.modeCopy')}</span>
                          </label>
                        </div>
                      )}
                    </div>
                    <div className="bot-skill-acts">
                      {ineligible ? null : cand.already_attached ? (
                        <span className="dim" data-already-attached>
                          {t('bots.skills.attached')}
                        </span>
                      ) : (
                        <button
                          type="button"
                          className="btn p"
                          data-local-skill-attach={key}
                          aria-label={
                            chosenMode === 'move_global'
                              ? t('bots.skills.confirmMoveAria', { name: cand.name })
                              : t('bots.skills.confirmCopyAria', { name: cand.name })
                          }
                          disabled={busy || atCap}
                          onClick={() => void handleAttach(cand)}
                        >
                          {chosenMode === 'move_global' ? t('bots.skills.confirmMove') : t('bots.skills.confirmCopy')}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </section>
  );
}

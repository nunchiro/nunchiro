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
  const [maxSkills, setMaxSkills] = useState(DEFAULT_MAX_SKILLS);
  const [pickerOpen, setPickerOpen] = useState(false);
  const [candidates, setCandidates] = useState<LocalSkillCandidate[] | null>(null);
  const [scanning, setScanning] = useState(false);
  const [mode, setMode] = useState<SkillAttachMode>('move_global');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>('');
  const [notice, setNotice] = useState('');

  const loadAttached = useCallback(async () => {
    try {
      const reply = await listBotSkills(core, bot.id);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      setError('');
    } catch (err) {
      setError(err);
      setSkills((prev) => prev ?? []);
    }
  }, [core, bot.id]);

  const loadScan = useCallback(async () => {
    setScanning(true);
    try {
      const reply = await scanLocalSkills(core, bot.id);
      setCandidates(reply.skills);
      setError('');
    } catch (err) {
      setError(err);
    } finally {
      setScanning(false);
    }
  }, [core, bot.id]);

  useEffect(() => {
    setSkills(null);
    setCandidates(null);
    setPickerOpen(false);
    setError('');
    setNotice('');
    void loadAttached();
  }, [bot.id, loadAttached]);

  const togglePicker = () => {
    const next = !pickerOpen;
    setPickerOpen(next);
    setNotice('');
    if (next) void loadScan();
  };

  const handleAttach = async (cand: LocalSkillCandidate) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const reply = await attachLocalSkill(core, bot.id, cand.source_kind, cand.name, mode);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRemove = async (name: string) => {
    if (busy) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const reply = await removeBotSkill(core, bot.id, name, false);
      setSkills(reply.skills);
      setMaxSkills(reply.max_skills);
      if (pickerOpen) await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const handleRestore = async (skill: AttachedBotSkill) => {
    if (busy || !skill.moved_from) return;
    setBusy(true);
    setError('');
    setNotice('');
    try {
      const reply = await restoreGlobalSkill(core, skill.moved_from, skill.name, bot.id);
      if (reply.skills) setSkills(reply.skills);
      else await loadAttached();
      setNotice(t('bots.skills.restored', { name: skill.name, path: reply.restored_path }));
      if (pickerOpen) await loadScan();
    } catch (err) {
      setError(err);
    } finally {
      setBusy(false);
    }
  };

  const attachedCount = skills?.length ?? 0;
  const atCap = attachedCount >= maxSkills;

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

      <ErrorLine t={t} error={error ? rawError(error) : ''} />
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
                  <button
                    type="button"
                    className="btn"
                    data-bot-skill-restore={skill.name}
                    disabled={busy}
                    onClick={() => void handleRestore(skill)}
                  >
                    {t('bots.skills.restore')}
                  </button>
                )}
                <button
                  type="button"
                  className="btn"
                  data-bot-skill-remove={skill.name}
                  disabled={busy}
                  onClick={() => void handleRemove(skill.name)}
                >
                  {t('bots.skills.remove')}
                </button>
              </div>
            </div>
          ))}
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

          <div className="bot-skills-modes" role="radiogroup" aria-label={t('bots.skills.modeLabel')}>
            <label className="bot-skills-mode" data-mode="move_global" data-selected={mode === 'move_global' || undefined}>
              <input
                type="radio"
                name={`bot-skill-mode-${bot.id}`}
                value="move_global"
                checked={mode === 'move_global'}
                onChange={() => setMode('move_global')}
              />
              <span>
                <b>{t('bots.skills.modeMove')}</b>
                <small className="dim">{t('bots.skills.modeMoveHint')}</small>
              </span>
            </label>
            <label className="bot-skills-mode" data-mode="copy" data-selected={mode === 'copy' || undefined}>
              <input
                type="radio"
                name={`bot-skill-mode-${bot.id}`}
                value="copy"
                checked={mode === 'copy'}
                onChange={() => setMode('copy')}
              />
              <span>
                <b>{t('bots.skills.modeCopy')}</b>
                <small className="dim">{t('bots.skills.modeCopyHint')}</small>
              </span>
            </label>
          </div>

          {atCap && (
            <div className="bot-skills-cap dim" role="status">
              {t('bots.skills.capReached', { max: maxSkills })}
            </div>
          )}

          {scanning && candidates === null ? (
            <span className="bot-skills-empty dim">{t('bots.skills.scanning')}</span>
          ) : !candidates || candidates.length === 0 ? (
            <span className="bot-skills-empty dim">{t('bots.skills.noneFound')}</span>
          ) : (
            <div className="bot-skills-candidates">
              {candidates.map((cand) => {
                const key = `${cand.source_kind}:${cand.name}`;
                const ineligible = Boolean(cand.ineligible_reason);
                return (
                  <div
                    className="bot-skill-cand"
                    key={key}
                    data-local-skill={key}
                    data-ineligible={ineligible || undefined}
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
                          disabled={busy || atCap}
                          onClick={() => void handleAttach(cand)}
                        >
                          {mode === 'move_global' ? t('bots.skills.confirmMove') : t('bots.skills.confirmCopy')}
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

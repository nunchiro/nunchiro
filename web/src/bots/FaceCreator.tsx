// User-chosen bot portrait studio: pick any connected agent, copy Sunlit PixelBot prompt,
// drag-and-drop / Finder file picker upload, or 1-click bundled Sunlit PixelBot presets.
import { useEffect, useMemo, useState, type DragEvent } from 'react';
import type { AcpRow, CoreClient, TerminalAgent } from '../api';
import { ErrorLine, rawError, startSessionOp } from '../errors';
import type { T } from '../i18n';
import { Icon } from '../icons/Icon';
import { isAllowedFaceImage } from '../images/nativeDrop';
import { acpNewDefaults } from '../settings/agents/newDefaults';
import { copyText } from '../terminal/clipboard';
import type { AgentKind, Session } from '../types';
import type { Bot } from './bots';
import { buildS01PortraitPrompt, S01_AVATARS, type S01Avatar } from './s01Avatars';

type AgentOption = {
  id: string;
  label: string;
  kind: AgentKind;
  acp?: string;
  badgeKey: 'bots.face.studio.kindTerminal' | 'bots.face.studio.kindAcp';
};

function agentOptions(terminal: TerminalAgent[], acp: AcpRow[]): AgentOption[] {
  const out: AgentOption[] = [];
  for (const row of terminal) {
    if (!row.found) continue;
    if (row.agent === 'claude') {
      out.push({ id: 'claude', label: 'Claude Code', kind: 'claude', badgeKey: 'bots.face.studio.kindTerminal' });
    } else if (row.agent === 'codex') {
      out.push({ id: 'codex', label: 'Codex', kind: 'codex', badgeKey: 'bots.face.studio.kindTerminal' });
    }
  }
  for (const a of acp) {
    if (!a.name || !a.acp || a.state !== 'approved') continue;
    out.push({ id: `acp:${a.name}`, label: a.label || a.name, kind: 'acp', acp: a.name, badgeKey: 'bots.face.studio.kindAcp' });
  }
  return out;
}

export function FaceCreator({
  core,
  t,
  bot,
  job,
  bots,
  agents,
  project,
  busy,
  onPickFile,
  onUploadFile,
  onOpenSession,
  onClose,
}: {
  core: CoreClient;
  t: T;
  bot: Bot;
  job?: string;
  bots: Bot[];
  agents: AcpRow[];
  project: string;
  busy: boolean;
  onPickFile: () => void;
  onUploadFile: (file: File) => Promise<void>;
  onOpenSession: (id: string) => void;
  onClose: () => void;
}) {
  const [terminalAgents, setTerminalAgents] = useState<TerminalAgent[]>([]);
  const [acpAgents, setAcpAgents] = useState<AcpRow[]>(agents);
  const [agentsLoaded, setAgentsLoaded] = useState(false);

  useEffect(() => {
    let live = true;
    void core
      .acpAgents()
      .then((res) => {
        if (!live) return;
        setTerminalAgents(res.terminal ?? []);
        setAcpAgents(res.acp ?? []);
        setAgentsLoaded(true);
      })
      .catch(() => {
        if (!live) return;
        setAgentsLoaded(true);
      });
    return () => {
      live = false;
    };
  }, [core]);

  const options = useMemo(() => agentOptions(terminalAgents, acpAgents), [terminalAgents, acpAgents]);
  const [pickedId, setPickedId] = useState<string>('');
  const chosen = options.find((o) => o.id === pickedId) ?? options[0];
  const [copied, setCopied] = useState(false);
  const [starting, setStarting] = useState(false);
  const [applying, setApplying] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [err, setErr] = useState('');

  useEffect(() => {
    if (options.length > 0 && !options.some((o) => o.id === pickedId)) {
      setPickedId(options[0].id);
    }
  }, [options, pickedId]);

  useEffect(() => {
    if (!copied) return;
    const id = setTimeout(() => setCopied(false), 2500);
    return () => clearTimeout(id);
  }, [copied]);

  const otherBots = useMemo(
    () =>
      bots
        .filter((b) => b.id !== bot.id)
        .map((b) => {
          const match = S01_AVATARS.find((a) => a.label.toLowerCase() === b.name.toLowerCase() || a.slug === b.id);
          return { name: b.name, archetype: match?.archetype };
        }),
    [bots, bot.id],
  );

  const prompt = useMemo(
    () =>
      buildS01PortraitPrompt({
        botId: bot.id,
        botName: bot.name,
        botJob: job,
        otherBots,
      }),
    [bot.id, bot.name, job, otherBots],
  );

  const copyPrompt = () => {
    void copyText(prompt).then((ok) => {
      if (ok) setCopied(true);
    });
  };

  const startWithChosenAgent = async () => {
    if (!chosen || !project || starting || busy || applying) return;
    setErr('');
    setStarting(true);
    try {
      const acpDef = chosen.acp ? acpNewDefaults(chosen.acp) : null;
      const sessionSpec = {
        kind: chosen.kind,
        project,
        model: acpDef?.model ?? null,
        effort: acpDef?.effort ?? null,
        resume: null,
        ...(chosen.acp ? { args: [chosen.acp] } : {}),
      };
      const reply = (await core.request(startSessionOp(sessionSpec))) as { session?: Session };
      const id = reply.session?.id;
      if (!id) throw new Error(t('bots.face.create.startFailed'));
      await core.agentPrompt(id, prompt);
      onOpenSession(id);
    } catch (e) {
      setErr(rawError(e));
    } finally {
      setStarting(false);
    }
  };

  const applyPreset = async (preset: S01Avatar) => {
    if (busy || starting || applying) return;
    setErr('');
    setApplying(true);
    try {
      const res = await fetch(preset.src);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const blob = await res.blob();
      const file = new File([blob], `${preset.slug}.png`, { type: 'image/png' });
      await onUploadFile(file);
    } catch (e) {
      setErr(rawError(e));
    } finally {
      setApplying(false);
    }
  };

  const onDragOver = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    if (!dragging) setDragging(true);
  };
  const onDragLeave = (e: DragEvent<HTMLDivElement>) => {
    if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
    setDragging(false);
  };
  const onDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragging(false);
    const file = e.dataTransfer?.files?.[0];
    if (!file) return;
    if (!isAllowedFaceImage(file)) {
      setErr('Portrait must be PNG, JPEG, WebP, or HEIC.');
      return;
    }
    setErr('');
    void onUploadFile(file);
  };

  const locked = busy || starting || applying;

  return (
    <section className="bot-card face-studio" data-bot-face-studio aria-label={t('bots.face.studio.title')}>
      <header>
        {t('bots.face.studio.title')}
        <span className="sp" />
        <button type="button" className="btn" data-bot-face-studio-close onClick={onClose}>
          {t('bots.face.studio.close')}
        </button>
      </header>

      <div className="face-studio-sec">
        <div className="face-studio-sub">{t('bots.face.studio.agentTitle')}</div>
        <p className="dim face-studio-note">{t('bots.face.studio.agentNote')}</p>
        {options.length > 0 ? (
          <div className="face-agent-picks" role="radiogroup" aria-label={t('bots.face.studio.agentTitle')}>
            {options.map((opt) => (
              <button
                key={opt.id}
                type="button"
                role="radio"
                aria-checked={chosen?.id === opt.id}
                className="face-agent-opt"
                data-face-agent-opt={opt.id}
                onClick={() => setPickedId(opt.id)}
              >
                <span>{opt.label}</span>
                <small className="dim">{t(opt.badgeKey)}</small>
              </button>
            ))}
          </div>
        ) : (
          agentsLoaded && <p className="dim face-studio-note" data-face-no-agents>{t('bots.face.studio.noAgents')}</p>
        )}
        <div className="face-studio-acts">
          <button
            type="button"
            className="btn p"
            data-face-start-agent
            disabled={locked || !project || !chosen}
            aria-busy={starting || undefined}
            onClick={() => void startWithChosenAgent()}
          >
            {t('bots.face.studio.startWith', { agent: chosen?.label ?? '' })}
          </button>
          <button type="button" className="btn" data-face-copy-prompt onClick={copyPrompt}>
            {t(copied ? 'bots.face.studio.copied' : 'bots.face.studio.copyPrompt')}
          </button>
        </div>
        <details className="face-prompt-fold">
          <summary>{t('bots.face.studio.previewPrompt')}</summary>
          <pre className="face-prompt-pre" data-face-prompt-text>{prompt}</pre>
        </details>
      </div>

      <div
        className="face-dropzone"
        data-bot-face-dropzone
        data-bot-face-drop
        data-drop-active={dragging || undefined}
        onDragOver={onDragOver}
        onDragLeave={onDragLeave}
        onDrop={onDrop}
      >
        <Icon name="plus" size={14} />
        <span>{t('bots.face.studio.dropHint')}</span>
        <button type="button" className="btn" data-face-finder-pick disabled={locked} onClick={onPickFile}>
          {t('bots.face.studio.finder')}
        </button>
      </div>

      <div className="face-studio-sec">
        <div className="face-studio-sub">{t('bots.face.studio.presetsTitle')}</div>
        <div className="face-preset-grid" data-face-preset-grid>
          {S01_AVATARS.map((item) => (
            <button
              key={item.slug}
              type="button"
              className="face-preset-btn"
              data-s01-preset={item.slug}
              title={`${item.label} — ${item.archetype}`}
              disabled={locked}
              onClick={() => void applyPreset(item)}
            >
              <img className="face-preset-img" src={item.src} alt={item.label} width={44} height={44} />
              <span className="wordcut">{item.label}</span>
            </button>
          ))}
        </div>
      </div>

      <ErrorLine t={t} error={err} className="dim" />
    </section>
  );
}

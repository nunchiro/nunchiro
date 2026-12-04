// Phase 3 PR 2 & PR 1A Commit 6 (§4.10): provider row helpers and the single-column searchable Agent catalogue
// displayed in the Providers split detail pane when "+ Add agent" is selected.
import { useState } from 'react';
import { PLAIN } from '../../plainText';
import { type Account, type AccountUsage, type AcpRow, type CoreClient } from '../../api';
import type { Key } from '../../i18n';
import { Icon } from '../../icons/Icon';
import { openExternal } from '../../sandbox/link';
import { DEFAULT_AGENT } from '../onboarding/state';
import { useFeatureSetting } from '../useFeatureSetting';
import { AcpSteps, costWord } from './steps';
import { TileLinks } from './failed';
import { AGENT_TILES, KEY_TILES, Mark, ProviderForm, UNCONFIRMED } from './providers';
import { limitUsed, pillTone, usedBar } from './sections';
import { Block } from './head';

type T = (key: Key, args?: Record<string, string | number>) => string;

const CHECK_MARK = (
  <svg className="tl-check" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M3 8.5l3.2 3.2L13 4.8" />
  </svg>
);

/** The tile whose form is showing: a known row, a name from UNCONFIRMED, or 'custom' for the Custom form. `steps`: a listed
 *  agent's four add steps (steps.tsx); its Change, and every other tile, is the form. */
export type AddForm = { row: AcpRow | null; start?: { name: string; label: string }; id: string; steps?: boolean } | null;

/** One line under a provider's head: the picked account's session and weekly limits, as the account list draws them; nothing
 *  when the account has none. */
export function UsageLine({ t, account, usage }: { t: T; account?: Account; usage: AccountUsage[] | null }) {
  const row = account && usage?.find((u) => u.agent === account.agent && u.id === account.id);
  if (!row?.session && !row?.weekly) return null;
  return (
    <div className="pk3-usage" data-usage={account!.agent}>
      {row.session && (
        <span className="acct-chip lim" data-tone={pillTone(row.session)} style={usedBar(row.session)}>
          {t('usage.v4.session')} · {limitUsed(t, row.session)}
        </span>
      )}
      {row.weekly && (
        <span className="acct-chip lim" data-tone={pillTone(row.weekly)} style={usedBar(row.weekly)}>
          {t('usage.v4.weekly')} · {limitUsed(t, row.weekly)}
        </span>
      )}
    </div>
  );
}

/** The open row's own way to make it the default agent; gone once it is. */
export function UseAsDefault({ t, id, block }: { t: T; id: string; block?: boolean }) {
  const [agent, setAgent] = useFeatureSetting(DEFAULT_AGENT);
  if (agent === id) return null;
  const button = (
    <div className="pk3-use">
      <button type="button" className="btn" onClick={() => setAgent(id)}>
        {t('picker3.useAsDefault')}
      </button>
    </div>
  );
  return block ? <Block title={t('agents.new.title')}>{button}</Block> : button;
}

/** Single-column searchable Agent catalogue shown in the detail pane when "+ Add agent" is selected (§4.10). */
export function AddAgentCatalogue({
  t,
  core,
  rows,
  entries,
  form,
  setForm,
  onRecheck,
  onApproved,
  onStepsApproved,
}: {
  t: T;
  core: CoreClient;
  rows: AcpRow[];
  entries: AcpRow[];
  form: AddForm;
  setForm: (f: AddForm) => void;
  onRecheck: () => void;
  onApproved: (label: string, name?: string) => void;
  onStepsApproved: (row: AcpRow) => void;
}) {
  const [query, setQuery] = useState('');
  const needle = query.trim().toLowerCase();

  const agentIds = AGENT_TILES.filter((id) => rows.some((r) => r.name === id) || UNCONFIRMED.some((u) => u.name === id));
  const keyIds = KEY_TILES.filter((id) => rows.some((r) => r.name === id));
  const allIds = [...agentIds, ...keyIds];

  const items = allIds
    .map((id) => {
      const unconfirmed = UNCONFIRMED.find((u) => u.name === id);
      const r = rows.find((x) => x.name === id);
      const name = r?.label ?? unconfirmed?.label ?? id;
      const service = KEY_TILES.includes(id);
      const steps = !!r?.setup && r.acp && !service;
      const subtitle = service
        ? t('providers.groupKeys')
        : r && !r.acp && r.found_path
          ? t('providers.terminalOnly')
          : steps && r?.setup
            ? t(costWord(r.setup.cost))
            : r?.found_path
              ? t('providers.installed')
              : id;
      return { id, unconfirmed, r, name, service, steps, subtitle };
    })
    .filter((item) => !needle || item.name.toLowerCase().includes(needle) || item.id.toLowerCase().includes(needle) || item.subtitle.toLowerCase().includes(needle));

  if (form) {
    const formTitle = form.row?.label ?? form.start?.label ?? t('providersPage.customCommand');
    return (
      <div className="psplit-cat-form" data-add-body="">
        <div className="psplit-cat-bar">
          <button type="button" className="btn prv-ghost psplit-back-inline" onClick={() => setForm(null)}>
            <span aria-hidden="true">‹</span> {t('providersPage.catalogue')}
          </button>
          <span className="psplit-cat-name">{formTitle}</span>
          {form.steps && form.row && (
            <button type="button" className="btn prv-ghost psplit-sec-act" onClick={() => setForm({ ...form, steps: false })}>
              {t('providers.custom')}
            </button>
          )}
        </div>
        {form.steps && form.row ? (
          <AcpSteps
            key={form.id}
            t={t}
            core={core}
            row={rows.find((x) => x.name === form.row!.name) ?? form.row}
            onChange={() => setForm({ ...form, steps: false })}
            onRecheck={onRecheck}
            onApproved={() => onStepsApproved(form.row!)}
          />
        ) : (
          <ProviderForm
            key={form.id}
            t={t}
            core={core}
            row={form.row}
            start={form.start}
            taken={entries.map((r) => r.name)}
            onClose={() => setForm(null)}
            onApproved={(view) => onApproved(form.row?.label ?? form.start?.label ?? view.name, view.name)}
          />
        )}
      </div>
    );
  }

  return (
    <div className="psplit-cat" data-add-body="">
      <div className="psplit-cat-search">
        <Icon name="search" size={14} />
        <input
          {...PLAIN}
          className="search"
          type="search"
          aria-label={t('providersPage.searchCatalogue')}
          placeholder={t('providersPage.searchCatalogue')}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          autoComplete="off"
          spellCheck={false}
        />
      </div>
      <div className="psplit-rows">
        {items.length === 0 && <p className="psplit-empty">{t('providersPage.noMatches')}</p>}
        {items.map(({ id, unconfirmed, r, name, service, steps, subtitle }) => {
          const added = r?.state != null;
          const terminalOnly = !!r && !r.acp && !!r.found_path;
          const install = !service && (r ? !r.found_path : !!unconfirmed?.url);
          const url = r?.install_url ?? unconfirmed?.url;
          const opensExternal = !steps && install && !!url;
          const pick = () => setForm({ row: r ?? null, start: unconfirmed && { name: unconfirmed.name, label: unconfirmed.label }, id, steps });
          const actionLabel = steps || install ? t('providers.install') : t('providers.setUp');
          return (
            <div key={id} className={`psplit-row psplit-cat-row${added ? ' done' : ''}`} data-tile={id}>
              <Mark name={id} service={service} />
              <div className="psplit-cat-meta">
                <span className="psplit-cat-title" title={name}>
                  {name}
                </span>
                <span className="psplit-cat-sub">{subtitle}</span>
              </div>
              <span className="psplit-cat-act">
                <TileLinks t={t} id={id} row={r} />
                {added ? (
                  <span className="psplit-cat-done">
                    {CHECK_MARK}
                    {t(r.state === 'approved' ? 'providers.approved' : 'providers.needsApproval')}
                  </span>
                ) : terminalOnly ? (
                  <span className="psplit-cat-done">{t('providers.terminalOnly')}</span>
                ) : (
                  <button
                    type="button"
                    className="btn"
                    aria-label={`${actionLabel} ${name}`}
                    onClick={() => {
                      if (steps) return pick();
                      if (install && url) void openExternal(url);
                      if (!r || r.found_path || service) pick();
                    }}
                  >
                    {actionLabel}
                    {opensExternal && <span aria-hidden="true"> ↗</span>}
                  </button>
                )}
              </span>
            </div>
          );
        })}
      </div>
      <div className="psplit-cat-foot">
        <button type="button" className="btn prv-ghost withicon" onClick={() => setForm({ row: null, id: 'custom' })}>
          <Icon name="plus" size={14} />
          {t('providersPage.customCommand')}
        </button>
      </div>
    </div>
  );
}

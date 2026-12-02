// Phase 3 PR 2: the provider rows' new parts, moved out of AccountsPage.tsx: the add-an-agent row (open by default, closable,
// with its tile groups, the Custom form and the add steps unchanged), the head's usage line and the "Use as default" button.
import type { RefObject } from 'react';
import { type Account, type AccountUsage, type AcpRow, type CoreClient } from '../../api';
import type { Key } from '../../i18n';
import { Icon } from '../../icons/Icon';
import { openExternal } from '../../sandbox/link';
import { DEFAULT_AGENT } from '../onboarding/state';
import { useFeatureSetting } from '../useFeatureSetting';
import { AcpSteps, costWord } from './steps';
import { TileSlot } from './failed';
import { AGENT_TILES, Chevron, KEY_TILES, Mark, ProviderForm, UNCONFIRMED } from './providers';
import { limitUsed, pillTone, usedBar } from './sections';
import { Block } from './head';

type T = (key: Key, args?: Record<string, string | number>) => string;

const CHECK_MARK = (
  <svg className="tl-check" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M3 8.5l3.2 3.2L13 4.8" />
  </svg>
);
const EXT_MARK = (
  <svg className="tl-ext" viewBox="0 0 16 16" aria-hidden="true">
    <path d="M9.5 2.5h4v4M13.5 2.5L8 8M12 9.5v3a1 1 0 0 1-1 1H3.5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h3" />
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
      {row.session && <span className="acct-chip lim" data-tone={pillTone(row.session)} style={usedBar(row.session)}>{t('usage.v4.session')} · {limitUsed(t, row.session)}</span>}
      {row.weekly && <span className="acct-chip lim" data-tone={pillTone(row.weekly)} style={usedBar(row.weekly)}>{t('usage.v4.weekly')} · {limitUsed(t, row.weekly)}</span>}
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
  return block ? <Block title={t('agents.new.title')}>{button}</Block> : button; // an ACP row has no other defaults here: the picker holds them
}

export function AddAgentRow({ t, core, rows, entries, form, setForm, open, setOpen, at, onRecheck, onApproved, onStepsApproved }: {
  t: T;
  core: CoreClient;
  rows: AcpRow[];
  entries: AcpRow[];
  form: AddForm;
  setForm: (f: AddForm) => void;
  open: boolean;
  setOpen: (open: boolean) => void;
  at: RefObject<HTMLDivElement | null>;
  onRecheck: () => void;
  onApproved: (label: string) => void;
  onStepsApproved: (row: AcpRow) => void;
}) {
  const tile = (id: string) => {
    const unconfirmed = UNCONFIRMED.find((u) => u.name === id);
    const r = rows.find((x) => x.name === id);
    const name = r?.label ?? unconfirmed?.label ?? id;
    const label = <span className="prv-tname" title={name}>{name}</span>;
    const service = KEY_TILES.includes(id);
    const on = form?.id === id;
    const steps = !!r?.setup && r.acp && !service;
    const pick = () => setForm(on ? null : { row: r ?? null, start: unconfirmed && { name: unconfirmed.name, label: unconfirmed.label }, id, steps });
    if (r?.state != null)
      return (
        <div key={id} className="prv-tile done" data-tile={id}>
          <Mark name={id} service={service} />
          {label}
          <span className="prv-st">{CHECK_MARK}</span>
        </div>
      );
    // Aider and the like run in a terminal: there is no ACP form for them.
    if (r && !r.acp && r.found_path)
      return (
        <div key={id} className="prv-tile" data-tile={id} title={t('providersSteps.terminalOnly')}>
          <Mark name={id} />
          {label}
          <span className="prv-st">{t('providers.terminalOnly')}</span>
        </div>
      );
    const install = !service && (r ? !r.found_path : unconfirmed?.url);
    const url = r?.install_url ?? unconfirmed?.url;
    return (
      <button key={id} type="button" className={`prv-tile go${on ? ' on' : ''}`} data-tile={id} aria-pressed={on} onClick={() => {
        // A listed agent's steps show its install command; only a tool with no steps sends you to its page.
        if (steps) return pick();
        if (install && url) void openExternal(url);
        if (!r || r.found_path || service) pick();
      }}>
        <Mark name={id} service={service} />
        {label}
        <span className="prv-st">
          {steps && r?.setup ? (
            t(costWord(r.setup.cost))
          ) : install ? (
            <>
              {t('providers.install')}
              {EXT_MARK}
            </>
          ) : !service && r ? (
            t('providers.installed')
          ) : (
            t('providers.setUp') // vc-4 (look 1117): a tile set up by hand (an API key, a tool with no install page) says so
          )}
        </span>
      </button>
    );
  };
  // Look 1117 v10 C-N3: at a 900 pt window three columns cut the names ("Gemini…", "OpenC…") and wrapped "Set up"; a tile
  // keeps about 200 px, so a narrow page takes fewer columns (at most `n`, the gap is the grid's 8 px).
  const tiles = (ids: string[], n = ids.length === 4 ? 4 : 3) => (
    <div className="prv-grid" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(max(200px, calc((100% - ${n - 1} * var(--sp-8)) / ${n})), 1fr))` }}>
      {ids.map((id) => <TileSlot key={id} t={t} id={id} row={rows.find((r) => r.name === id)}>{tile(id)}</TileSlot>)}
    </div>
  );

  return (
    <div className="prv-sec" ref={at}>
      <div className="prv-head">
        <h3>{t('providers.addAgent')}</h3>
        <span className="prv-pr">
          {open && (
            <button type="button" className="btn prv-ghost flush" aria-pressed={form?.id === 'custom'} onClick={() => setForm(form?.id === 'custom' ? null : { row: null, id: 'custom' })}>
              <Icon name="plus" size={14} />
              {t('providers.custom')}
            </button>
          )}
          <Chevron open={open} label={t('picker3.addToggle')} onClick={() => setOpen(!open)} />
        </span>
      </div>
      {open && (
        <div className="scard prv-card" data-add-body="">
          <div className="prv-pick">
            <h6>{t('providers.groupAgents')}</h6>
            {tiles(AGENT_TILES.filter((id) => rows.some((r) => r.name === id) || UNCONFIRMED.some((u) => u.name === id)))}
          </div>
          <div className="prv-pick">
            <h6>{t('providers.groupKeys')}</h6>
            {tiles(KEY_TILES.filter((id) => rows.some((r) => r.name === id)))}
          </div>
          {form?.steps && form.row && <AcpSteps key={form.id} t={t} core={core} row={rows.find((x) => x.name === form.row!.name) ?? form.row} onChange={() => setForm({ ...form, steps: false })} onRecheck={onRecheck} onApproved={() => onStepsApproved(form.row!)} />}
          {form && !form.steps && <ProviderForm key={form.id} t={t} core={core} row={form.row} start={form.start} taken={entries.map((r) => r.name)} onClose={() => setForm(null)} onApproved={(view) => onApproved(form.row?.label ?? form.start?.label ?? view.name)} />}
        </div>
      )}
    </div>
  );
}

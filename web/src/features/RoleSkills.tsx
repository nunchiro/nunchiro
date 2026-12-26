// Settings > Extensions > Skills > Roles: the skills whose text each new worker of a role gets. The core keeps the lists and the
// texts (`role_skills`, the local window's only). A press saves at once with the lists on the screen as `seen`, so the core
// refuses it when another window was faster; the view then shows the new lists and never repeats the press.
// The lists of another Mac come in one read (`role_skills_seen`) and cannot be changed from here.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import type { CoreClient } from '../api';
import { ErrorDetails, ErrorLine, explainError, rawError } from '../errors';
import type { Key, T } from '../i18n';
import { Icon } from '../icons/Icon';
import { imeKey } from '../keys';
import { readRoles } from '../lead/tasks';
import { PLAIN } from '../plainText';
import './role-skills.css';

type Row = { name: string; sha256: string; always: boolean; state: 'ok' | 'source_changed' | 'gone' | 'broken' | 'refused'; line: string; bytes: number; /** The user's own skill, read together with this row, or why it could not be read. */ original?: Row; unread?: unknown };
type Shown = { role: string; skills: Row[]; head_bytes: number; head_limit: number };
type Refused = { role: string; error: unknown; skill: string; /** Another skill of the role, whose damaged copy stopped the press. */ copy?: string };
/** nunchiro-wire `MAX_ALWAYS` and `MAX_WHEN_NEEDED`. */
const MAX = { always: 3, needed: 8 };
/** The core's `HEAD_MAX`; another Mac does not send it. */
const HEAD_LIMIT = 24 * 1024;
const MARKS = ['source_changed', 'gone', 'broken'] as const;
const KNOWN_ROLES = ['Builder', 'Reviewer', 'Scout'];

const kb = (bytes: number) => `${(bytes / 1024).toFixed(1)} KB`;
const pins = (rows: Row[]) => rows.map(({ name, sha256 }) => ({ name, sha256 }));
const lists = (rows: Row[]) => ({ skills_always: pins(rows.filter((r) => r.always)), skills_when_needed: pins(rows.filter((r) => !r.always)) });
/** Why this list takes no more, or ''. */
const full = (t: T, rows: Row[], list: 'always' | 'needed') => (rows.filter((r) => r.always === (list === 'always')).length >= MAX[list] ? t(`roleSkills.${list}.full`, { n: MAX[list] }) : '');

/** `mac`: the user's other Mac whose lists these are; '' for this Mac. */
export function RolesView({ core, t, mac }: { core: CoreClient; t: T; mac: string }) {
  const [roles, setRoles] = useState<Shown[] | null>(null);
  const [failed, setFailed] = useState<unknown>(null);
  const [own, setOwn] = useState<Row[] | null>(null); // the user's own skills; null until the picker or a damaged copy needs them
  const [open, setOpen] = useState('');
  const [menu, setMenu] = useState('');
  const [query, setQuery] = useState<string | null>(null); // null: the picker is closed
  const [refused, setRefused] = useState<Refused | null>(null);
  const [busy, setBusy] = useState(false); // a save runs: the next one needs its lists
  const turn = useRef(0);
  const root = useRef<HTMLDivElement>(null);
  const focus = useRef('');
  // The control that a press leads to may be drawn only later, so the focus waits for it.
  useLayoutEffect(() => {
    const el = focus.current && root.current?.querySelector<HTMLElement>(focus.current);
    if (el) ((focus.current = ''), el.focus({ preventScroll: true }));
  });

  const ask = async (operation: string, role: string, more = {}) => (await core.request({ op: 'role_skills', operation, role, ...more })) as Shown;
  const readOwn = (role: string) => ask('choices', role).then((r) => setOwn(r.skills));
  /** Gives each row its original: the line of a damaged one, and the hash that a press sends, so the core refuses a version that the row does not stand for. */
  const versions = async (shown: Shown[], always = false) => {
    const some = shown.find((r) => always || r.skills.some((s) => s.state === 'broken' || s.state === 'source_changed'));
    if (!some) return shown;
    let now: Row[] = [];
    let unread: unknown;
    try {
      now = (await ask('choices', some.role)).skills;
      setOwn(now);
    } catch (error) {
      unread = error;
    }
    return shown.map((r) => ({ ...r, skills: r.skills.map((s) => ({ ...s, unread, original: now.find((o) => o.name === s.name) })) }));
  };
  const read = async () => {
    const all = await readRoles(core);
    const shown = await Promise.all(all.filter((r) => !r.coordinates).map((r) => ask('preview', r.name)));
    return versions(shown);
  };
  const readMac = async () => {
    const { roles } = (await core.request({ op: 'role_skills_seen' })) as { roles: (Omit<Shown, 'skills' | 'head_limit'> & { skills: Omit<Row, 'sha256'>[] })[] };
    if (!roles.length) throw new Error('the roles of that Mac cannot be read'); // an empty screen would say nothing
    return roles.map((r) => ({ ...r, head_limit: HEAD_LIMIT, skills: r.skills.map((s) => ({ ...s, sha256: '' })) }));
  };
  const load = async () => {
    const mine = ++turn.current; // the scope can read again: only the last read counts
    setFailed(null);
    setRoles(null);
    try {
      const shown = await (mac ? readMac() : read());
      if (mine === turn.current) setRoles(shown);
    } catch (error) {
      if (mine === turn.current) setFailed(error);
    }
  };
  const again = () => ((focus.current = '[data-role]'), void load());
  useEffect(() => void load(), [core]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!menu) return;
    const away = (e: PointerEvent) => !(e.target as Element).closest?.('.rs-menu, .rs-how') && setMenu('');
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [menu]);

  const put = ([next]: Shown[]) => setRoles((all) => all && all.map((r) => (r.role === next.role ? next : r)));
  const save = async (role: Shown, next: Row[], skill: string, then: string) => {
    if (busy) return;
    setBusy(true);
    setMenu('');
    setRefused(null);
    let to = then;
    try {
      const bare = next.find((r) => !r.sha256);
      if (bare) throw bare.unread ?? new Error(bare.original?.state === 'refused' ? bare.original.line : `skill "${bare.name}" changed while you chose it; look at it again`);
      put(await versions([await ask('set', role.role, { skills: lists(next), seen: lists(role.skills) })]));
    } catch (error) {
      const named = /^skill "([^"]+)"/.exec(rawError(error))?.[1];
      try {
        put(await versions([await ask('preview', role.role)], !!own));
        setRefused({ role: role.role, error, skill, copy: next.find((r) => r.name === named && r.state === 'broken')?.name });
      } catch (failure) {
        setFailed(failure); // the words of the refusal may promise a new list
        to = '.rs-note .btn';
      }
    }
    focus.current = to;
    setBusy(false);
  };
  const toggle = (role: string) => (setOpen(open === role ? '' : role), setMenu(''), setQuery(null), setRefused(null));
  const picker = (role: string) => {
    focus.current = query === null ? '.rs-q' : '[data-add]';
    setQuery(query === null ? '' : null);
    if (query === null) readOwn(role).catch((error) => (setQuery(null), setRefused({ role, error, skill: '' })));
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || (!menu && query === null)) return;
    e.stopPropagation(); // Settings closes on it
    if (imeKey(e)) return;
    e.preventDefault();
    focus.current = menu ? `[data-how="${menu}"]` : '[data-add]';
    if (menu) setMenu('');
    else setQuery(null);
  };

  const skillRow = (role: Shown, s: Row) => {
    const { original } = s;
    const lost = s.state === 'broken' && !mac && !s.unread && !original;
    const how = t(s.always ? 'roleSkills.always' : 'roleSkills.needed');
    const others = role.skills.filter((r) => r !== s);
    const back = `[data-how="${s.name}"]`;
    const line = mac || s.state !== 'broken' ? s.line : original?.state === 'ok' ? original.line : '';
    return (
      <div key={s.name} className="rs-skill" data-skill={s.name}>
        <SkillLine name={s.name} line={line} size={s.state === 'broken' ? '' : kb(s.bytes)}>
          {mac ? (
            <span className="rs-say">{how}</span>
          ) : (
            <button type="button" className="btn sm rs-how" data-how={s.name} aria-haspopup="menu" aria-expanded={menu === s.name} aria-disabled={busy || undefined} aria-label={t('roleSkills.whenIs', { role: role.role, skill: s.name, how })} onClick={() => !busy && ((focus.current = menu === s.name ? '' : '.rs-menu [aria-checked="true"]'), setMenu(menu === s.name ? '' : s.name))}>
              {how}
              <Icon name="chevron-down" size={10} />
            </button>
          )}
        </SkillLine>
        {menu === s.name && (
          <WhenMenu
            t={t}
            role={role}
            skill={s}
            onPick={(always) => (always === s.always ? ((focus.current = back), setMenu('')) : void save(role, [...others, { ...s, always }], s.name, back))}
            onRemove={() => void save(role, others, s.name, '[data-add]')}
          />
        )}
        {MARKS.some((m) => m === s.state) && (
          <Note bad={s.state === 'broken'} title={t(`roleSkills.${s.state}` as Key)} more={t(lost ? 'roleSkills.broken.gone' : (`roleSkills.${s.state}.more` as Key))}>
            {s.state !== 'gone' && !lost && !mac && (
              <button type="button" className="btn sm" aria-disabled={busy || undefined} onClick={() => void save(role, role.skills.map((r) => (r === s ? { ...s, sha256: original?.sha256 ?? '', state: 'ok' } : r)), s.name, back)}>
                {t(`roleSkills.${s.state}.do` as Key)}
              </button>
            )}
          </Note>
        )}
      </div>
    );
  };
  const body = (role: Shown) => (
    <div className="rs-in">
      {refused?.role === role.role && <Refusal t={t} refused={refused} />}
      {(['always', 'needed'] as const).map((list) => {
        const rows = role.skills.filter((r) => r.always === (list === 'always'));
        return (
          !!rows.length && (
            <div key={list} role="group" aria-label={t(`roleSkills.${list}`)}>
              <div className="rs-head">
                <b>{t(`roleSkills.${list}`)}</b>
                <span className="rs-grow">{t(`roleSkills.${list}.say`)}</span>
                <span>{t('roleSkills.of', { n: rows.length, max: MAX[list] })}</span>
              </div>
              {rows.map((s) => skillRow(role, s))}
            </div>
          )
        );
      })}
      {!role.skills.length && <p className="rs-none">{t('roleSkills.empty')}</p>}
      {!mac && (
        <div className="rs-add">
          <button type="button" className="btn sm" data-add aria-expanded={query !== null} onClick={() => picker(role.role)}>
            {t(query === null ? 'roleSkills.add' : 'roleSkills.done')}
          </button>
        </div>
      )}
      {query !== null && <Picker t={t} role={role} own={own} busy={busy} query={query} onQuery={setQuery} onAdd={(s) => void save(role, [...role.skills, { ...s, always: false }], s.name, '.rs-q')} />}
      {!!role.skills.length && (
        <div className="rs-meter">
          <span>{t('roleSkills.size')}</span>
          <progress aria-label={t('roleSkills.size')} max={role.head_limit} value={role.head_bytes} />
          <span className="rs-say">{t('roleSkills.sizeOf', { size: kb(role.head_bytes), limit: role.head_limit / 1024 })}</span>
        </div>
      )}
      <p className="rs-advice">{t('roleSkills.advice')}</p>
    </div>
  );
  return (
    <div className="rs" ref={root} onKeyDown={onKey}>
      <p className="rs-lead">{t('roleSkills.lead')}</p>
      {mac && <Note role="status" title={t('roleSkills.readOnly')} more={t('roleSkills.readOnly.more', { mac })} />}
      {/* The words that the rest of Extensions has for another Mac: an older app, no connection. */}
      {mac && <ErrorLine t={t} error={failed} retry={again} />}
      {!(mac && failed) && (
        <div className="scard">
          {/* With roles, the read failed after a save, and the save may have gone in. */}
          {failed ? (
            <Note bad role="alert" title={t('roleSkills.failed')} more={roles ? '' : t('roleSkills.failed.more')}>
              <button type="button" className="btn sm" onClick={again}>
                {t('roleSkills.again')}
              </button>
            </Note>
          ) : !roles ? (
            <p className="empty" role="status">
              {t('roleSkills.loading')}
            </p>
          ) : (
            roles.map((r) => (
              <div key={r.role} className="rs-role">
                <button type="button" className="rs-row" data-role={r.role} aria-expanded={open === r.role} onClick={() => toggle(r.role)}>
                  <Icon name="chevron-right" size={14} />
                  <span className="rs-grow rs-cut">
                    <b>{r.role}</b>&ensp;{KNOWN_ROLES.includes(r.role) && <span className="rs-say">{t(`roleSkills.does.${r.role}` as Key)}</span>}
                  </span>
                  <span className="rs-say">
                    {MARKS.map((m) => [m, r.skills.filter((s) => s.state === m).length] as const).map(([m, n]) => n > 0 && <span key={m}><span className={m === 'broken' ? 'rs-bad' : 'rs-warn'}>{t(`roleSkills.n.${m}`, { n })}</span> · </span>)}
                    {r.skills.length ? t(r.skills.length === 1 ? 'roleSkills.count.one' : 'roleSkills.count.other', { n: r.skills.length }) : t('roleSkills.none')}
                  </span>
                </button>
                {open === r.role && body(r)}
              </div>
            ))
          )}
        </div>
      )}
    </div>
  );
}

function SkillLine({ name, line, size, off, children }: { name: string; line: string; size: string; off?: boolean; children: ReactNode }) {
  return (
    <div className="rs-row">
      <div className="rs-grow">
        <div className={off ? 'rs-name rs-off' : 'rs-name'}>{name}</div>
        <div className={off ? 'rs-say' : 'rs-say rs-cut'} title={off ? undefined : line}>{line}</div>
      </div>
      {size && <span className="rs-say">{size}</span>}
      {children}
    </div>
  );
}

function Note({ title, more, bad, role, children }: { title: string; more: string; bad?: boolean; role?: 'alert' | 'status'; children?: ReactNode }) {
  return (
    <div className={bad ? 'rs-note bad' : 'rs-note'} role={role}>
      <b>{title}</b> {more}
      {children && <div>{children}</div>}
    </div>
  );
}

function Refusal({ t, refused: { error, skill, copy } }: { t: T; refused: Refused }) {
  const { what, todo, details, known } = explainError(t, error);
  if (copy) return <Note bad role="alert" title={t('roleSkills.err.copy', { skill: copy })} more={t('roleSkills.err.copy.more')} />;
  const long = what === t('roleSkills.err.long');
  return (
    <Note bad role="alert" title={what} more={long ? t('roleSkills.err.long.more', { skill }) : todo}>
      {!known && <ErrorDetails t={t} details={details} />}
    </Note>
  );
}

function WhenMenu({ t, role, skill, onPick, onRemove }: { t: T; role: Shown; skill: Row; onPick: (always: boolean) => void; onRemove: () => void }) {
  const move = (e: KeyboardEvent<HTMLDivElement>) => {
    const items = [...e.currentTarget.querySelectorAll<HTMLElement>('button:not(:disabled)')];
    const at = items.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    items.at(to % items.length)?.focus();
  };
  return (
    <div className="rs-menu" role="menu" aria-label={t('roleSkills.when', { role: role.role, skill: skill.name })} onKeyDown={move}>
      {(['always', 'needed'] as const).map((list) => {
        const on = skill.always === (list === 'always');
        const no = on ? '' : full(t, role.skills, list);
        return (
          <button key={list} type="button" role="menuitemradio" aria-checked={on} disabled={!!no} onClick={() => onPick(list === 'always')}>
            <span className="rs-tick">{on && <Icon name="check" size={12} />}</span>
            <span>
              {t(`roleSkills.${list}`)}
              <small>{no || t(`roleSkills.${list}.item`)}</small>
            </span>
          </button>
        );
      })}
      <button type="button" role="menuitem" className="rs-remove" onClick={onRemove}>
        <span className="rs-tick" />
        <span>{t('roleSkills.remove', { role: role.role })}</span>
      </button>
    </div>
  );
}

function Picker({ t, role, own, busy, query, onQuery, onAdd }: { t: T; role: Shown; own: Row[] | null; busy: boolean; query: string; onQuery: (q: string) => void; onAdd: (s: Row) => void }) {
  const no = full(t, role.skills, 'needed');
  const rows = (own ?? [])
    .filter((s) => !role.skills.some((r) => r.name === s.name))
    .map((s) => {
      const why = s.state === 'refused' && explainError(t, s.line);
      return { s, off: !!why, line: why ? `${why.what} ${why.todo}`.trim() : s.line };
    })
    .filter(({ s, line }) => `${s.name} ${line}`.toLowerCase().includes(query.trim().toLowerCase()))
    .sort((a, b) => Number(a.off) - Number(b.off));
  return (
    <div className="rs-pick">
      <input {...PLAIN} type="search" className="rs-q" placeholder={t('roleSkills.search')} aria-label={t('roleSkills.search')} value={query} onChange={(e) => onQuery(e.target.value)} />
      {rows.map(({ s, off, line }) => (
        <SkillLine key={s.name} name={s.name} line={off ? line : no || line} size={off ? '' : kb(s.bytes)} off={off}>
          {off ? (
            <span className="rs-say">{t('roleSkills.not')}</span>
          ) : (
            <button type="button" className="btn sm" aria-label={t('roleSkills.addName', { skill: s.name })} disabled={!!no} aria-disabled={busy || undefined} onClick={() => onAdd(s)}>
              {t('roleSkills.addOne')}
            </button>
          )}
        </SkillLine>
      ))}
      <div role="status">{own && !rows.length && <p className="rs-none">{t('roleSkills.nothing', { words: query })}</p>}</div>
    </div>
  );
}

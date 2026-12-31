// CHAT-MENUS (needs 121) and the four triggers: `/` commands and skills, `@` files and open desktop apps, `#` sessions; `!`
// (bash mode) is the box's own (useComposerSend grow). GUI entry points to the agent CLI's own features: a command is
// written into the box as `/name `; a file, open app/window, or session becomes a removable context chip (contextRefs.ts)
// that the send appends. Nothing is sent by a pick. Reads go through the core's read-only file ops (files_list,
// files_search) on the session's own folder and the desktop app's read-only open-apps bridge. Nothing is written.
import { useEffect, useMemo, useRef, useState } from 'react';
import type { CoreClient } from '../api';
import { listDir, type Entry } from '../files/api';
import { FileIcon } from '../files/FileIcon';
import type { Key, T } from '../i18n';
import { openSession } from '../tree';
import { Face, farFace } from '../bots/Face';
import { LEAD_FACE } from '../bots/bots';
import { botHere, leadSeatMate, useTeamNow } from '../lead/lead';
import { useFleet } from '../machines/fleet';
import { watchOnly } from '../machines/watch';
import { AgentLogo } from '../tree/AgentLogo';
import { childTotal, liveKid, sessionSlot } from '../tree/marks';
import { RowSlot } from '../tree/RowIcon';
import { sessionName } from '../Sidebar';
import { shownStatus, type Session } from '../types';
import { addRef, refKey, type Ref } from './contextRefs';
import { filterOpenApps, listOpenApps, type OpenApp } from './openApps';
import { promptEntries, stepPromptHistory, type PromptPosition } from './promptHistory';
import { chipOffered, openChip, openNative, OPENS_KEY, SLASH_COMMANDS, type Chip, type Opens } from './slashCommands';
import { AppIcon, CmdSym, SkillSym } from './symbols';
import '../tree/rowmark.css';
import './composer-menu.css';

type Sec = 'commands' | 'skills' | 'files' | 'apps' | 'sessions';
type Item = {
  label: string;
  hint: Key | '';
  sec: Sec;
  insert?: string;
  keep?: boolean;
  kind?: 'file' | 'dir';
  description?: string;
  ref?: Ref;
  agent?: Session;
  kid?: boolean;
  appRow?: 'header' | 'window';
  iconDataUrl?: string;
  opens?: Opens;
  chip?: Chip;
  aliases?: string[];
  unlocked?: boolean;
  /** Where a command row comes from: the CLI's own table, the project's folder, or the user's. */
  src?: 'builtin' | 'project' | 'user';
};
type Kind = 'slash' | 'at' | 'hash';
type Open = { kind: Kind; start: number; end: number; q: string };

/** Each trigger's sections in their order; the filter pills show when two of them have rows. */
const SECS: Record<Kind, Sec[]> = { slash: ['commands', 'skills'], at: ['files', 'apps'], hash: ['sessions'] };
const SEC_KEY: Record<Sec, Key> = { commands: 'composer.sec.commands', skills: 'composer.sec.skills', files: 'composer.files', apps: 'composer.sec.apps', sessions: 'composer.sec.sessions' };
/** The menus a runtime can use: an ACP agent takes `@path` and plain words, but no CLI slash command the window knows. */
const KINDS: Record<string, Kind[]> = { claude: ['slash', 'at', 'hash'], codex: ['slash', 'at', 'hash'], acp: ['at', 'hash'] };

const b = (name: string, hint: Key, sec: Sec = 'commands'): Item => ({ label: `/${name}`, hint, sec, insert: `/${name} ` });

// The CLIs' own commands (slashCommands.ts, a fixed table, not read from the CLI).
const BUILTIN: Record<string, Item[]> = Object.fromEntries(
  Object.entries(SLASH_COMMANDS).map(([kind, list]) => [kind, list.map((c): Item => ({ ...b(c.name, c.hint), opens: c.opens, chip: c.chip, aliases: c.aliases, unlocked: c.unlocked, src: 'builtin' }))]),
);
/** Claude's reload commands are offered to a Claude seat that is neither Home-locked nor read-only. A locked seat starts
 *  with a fixed set of tools, so it is not offered one that loads more. */
const GATED = new Set(BUILTIN.claude.filter((i) => i.unlocked).map((i) => i.label));
const unlockedClaude = (s: Session) => s.kind === 'claude' && !s.home_lock && !s.read_only && !s.side_chat;

/** Where the caret sits in a `/…` at the start, or an `@…` or `#…` at the start or after a space; null elsewhere. A space
 *  ends it, so a heading ("# Title") or a PR number followed by a word never stays a menu. */
export function triggerAt(value: string, caret: number): Open | null {
  const head = value.slice(0, caret);
  const s = /^\/(\S*)$/.exec(head);
  if (s) return { kind: 'slash', start: 0, end: caret, q: s[1] };
  const a = /(?:^|\s)([@#])(\S*)$/.exec(head);
  return a ? { kind: a[1] === '@' ? 'at' : 'hash', start: caret - a[2].length - 1, end: caret, q: a[2] } : null;
}

const none = () => [] as Entry[];

/** The project's own commands and skills (Claude): `.claude/commands/*.md`, `.claude/skills/*` and `.agents/skills/*`. */
async function projectItems(core: CoreClient, id: string): Promise<Item[]> {
  const [cmds, skills, agents] = await Promise.all([listDir(core, id, '.claude/commands').catch(none), listDir(core, id, '.claude/skills').catch(none), listDir(core, id, '.agents/skills').catch(none)]);
  return [
    ...cmds.filter((e) => e.kind === 'file' && e.name.endsWith('.md')).map((e) => b(e.name.slice(0, -3), 'composer.hint.projectCommand')),
    ...[...skills, ...agents].filter((e) => e.kind === 'dir').map((e) => b(e.name, 'composer.hint.projectSkill', 'skills')),
  ].map((i) => ({ ...i, src: 'project' }));
}

/** The user's own commands, skills and prompts (read only by the core); an error leaves the menu as it was. */
async function userItems(core: CoreClient, kind: 'claude' | 'codex'): Promise<Item[]> {
  const hint = { command: 'composer.hint.userCommand', skill: 'composer.hint.userSkill', prompt: 'composer.hint.userPrompt' } as const;
  const reply = await core.userCommands(kind).catch(() => ({ rows: [] }));
  return reply.rows.map((r) => ({ ...b(r.name, hint[r.source] ?? 'composer.hint.userCommand', r.source === 'skill' ? 'skills' : 'commands'), description: r.description, src: 'user' }));
}

/** OD28-01f: each session's own command and skill names (project and user), as the menu last read them. */
const OWN = new Map<string, Set<string>>();
/** Whether `/name` may be the project's or the user's own command or skill, which then wins over a built-in's Nunchiro
 *  view when the typed command is sent (useComposerSend). Read synchronously, so the send decides from one look at the
 *  box; before the first read it says yes, and the command goes to the agent as typed. */
export const ownCommand = (s: Session, name: string) => OWN.get(s.id)?.has(name) ?? true;

const MAX = 8;

/** Files for `@q`: the folder part of `q` is listed, and the core's search adds files that mention it. A folder keeps the
 *  menu open on its contents; a file becomes a chip. */
async function fileItems(core: CoreClient, id: string, q: string): Promise<Item[]> {
  const cut = q.lastIndexOf('/') + 1;
  const dir = q.slice(0, cut);
  const name = q.slice(cut).toLowerCase();
  const entries = await listDir(core, id, dir.replace(/\/$/, '')).catch(none);
  const file = (path: string, hint: Key | ''): Item => ({ label: path, hint, sec: 'files', kind: 'file', ref: { kind: 'file', path } });
  const listed: Item[] = entries
    .filter((e) => !e.ignored && e.name.toLowerCase().startsWith(name))
    .sort((x, y) => Number(y.kind === 'dir') - Number(x.kind === 'dir') || x.name.localeCompare(y.name))
    .map((e) => (e.kind === 'dir' ? { label: `${dir}${e.name}/`, hint: 'composer.hint.folder', sec: 'files', kind: 'dir', insert: `@${dir}${e.name}/`, keep: true } : file(`${dir}${e.name}`, ({ M: 'composer.hint.modified', A: 'composer.hint.new', '?': 'composer.hint.new' } as Record<string, Key>)[e.git ?? ''] ?? '')));
  if (!q || dir) return listed.slice(0, MAX);
  const found = (await core.request({ op: 'files_search', root: id, query: q, path: '' }).catch(() => ({ matches: [] }))) as { matches?: { path: string }[] };
  const seen = new Set(listed.map((i) => i.label));
  const searched = [...new Set((found.matches ?? []).map((m) => m.path))].filter((p) => !seen.has(p)).map((p) => file(p, ''));
  return [...listed, ...searched].slice(0, MAX);
}

/** Open desktop apps and their visible windows for `@q`: muted app header row followed by indented window rows. */
function appItems(apps: OpenApp[], q: string): Item[] {
  return filterOpenApps(apps, q).flatMap((app): Item[] => [
    {
      label: app.name,
      hint: '',
      sec: 'apps',
      appRow: 'header',
      iconDataUrl: app.iconDataUrl,
      ref: { kind: 'app', bundleId: app.bundleId, name: app.name, ...(app.iconDataUrl ? { iconDataUrl: app.iconDataUrl } : {}) },
    },
    ...app.windows.map(
      (win): Item => ({
        label: win.title,
        hint: '',
        sec: 'apps',
        appRow: 'window',
        kid: true,
        ref: { kind: 'app', bundleId: app.bundleId, name: app.name, windowId: win.windowId, windowTitle: win.title, ...(app.iconDataUrl ? { iconDataUrl: app.iconDataUrl } : {}) },
      }),
    ),
  ]);
}

/** Sessions for `#q`: every other agent session whose name has `q`, this project's first; a worker sits under its lead. */
function sessionItems(sessions: Session[], here: Session, q: string, name: (s: Session) => string): Item[] {
  const want = q.toLowerCase();
  const others = sessions.filter((s) => s.id !== here.id && s.kind !== 'shell' && name(s).toLowerCase().includes(want));
  const rank = (s: Session) => Number(s.project !== here.project);
  const leads = others.filter((s) => !s.parent || !others.some((p) => p.id === s.parent)).sort((x, y) => rank(x) - rank(y));
  const row = (s: Session, kid = false): Item => ({ label: name(s), hint: '', sec: 'sessions', ref: { kind: 'session', id: s.id, name: name(s) }, agent: s, kid });
  return leads.flatMap((l) => [row(l), ...others.filter((k) => k.parent === l.id).map((k) => row(k, true))]).slice(0, MAX);
}

export function ComposerMenu({ core, session, sessions = [], t }: { core: CoreClient; session: Session | null; sessions?: Session[]; t: T }) {
  const kind = session?.kind;
  const kinds = KINDS[kind ?? ''] ?? [];
  const team = useTeamNow();
  const fleet = useFleet(); // a changed link opens or closes the menus
  const live = !!session && session.state === 'running' && kinds.length > 0 && !watchOnly(session.machine);
  const root = useRef<HTMLSpanElement>(null);
  const [open, setOpen] = useState<Open | null>(null);
  const [sel, setSel] = useState(0);
  const [filter, setFilter] = useState<Sec | 'all'>('all');
  // Tagged with the session they were read from: this component outlives a tab switch (a keyed remount leaves its old DOM behind).
  const [project, setProject] = useState<{ id: string; items: Item[] } | null>(null);
  const [user, setUser] = useState<{ id: string; items: Item[] } | null>(null);
  const [files, setFiles] = useState<{ id: string; q: string; items: Item[] } | null>(null);
  const [openApps, setOpenApps] = useState<OpenApp[]>([]);
  const composing = useRef(false);

  // Read when the composer meets a session (for the typed-command check) and again each time the menu opens.
  const opening = open?.kind === 'slash';
  useEffect(() => {
    if ((kind !== 'claude' && kind !== 'codex') || !session || (!opening && OWN.has(session.id))) return;
    let stale = false;
    const id = session.id;
    void Promise.all([kind === 'claude' ? projectItems(core, id) : [], userItems(core, kind)]).then(([p, u]) => {
      OWN.set(id, new Set([...p, ...u].map((i) => i.label.slice(1))));
      if (stale) return;
      setProject({ id, items: p });
      setUser({ id, items: u });
    });
    return () => void (stale = true);
  }, [opening, kind, session?.id, core]);

  const q = open?.kind === 'at' ? open.q : null;
  const atOpen = open?.kind === 'at';
  useEffect(() => {
    if (!atOpen || !session) return void setOpenApps([]);
    let stale = false;
    void listOpenApps().then((list) => !stale && setOpenApps(list));
    return () => void (stale = true);
  }, [atOpen, session?.id]);

  useEffect(() => {
    if (q === null || !session) return void setFiles(null);
    let stale = false;
    const t = setTimeout(() => void fileItems(core, session.id, q).then((items) => !stale && setFiles({ id: session.id, q, items })), 120);
    return () => (clearTimeout(t), void (stale = true));
  }, [q, session?.id, core]);

  const openKind = open?.kind;
  useEffect(() => setFilter('all'), [openKind]);

  /** Every row the trigger offers now, in section order; the pills filter it. */
  const all = useMemo<Item[]>(() => {
    if (!open || !session) return [];
    if (open.kind === 'at') {
      const want = open.q.toLowerCase();
      const rawFiles = files && files.id === session.id ? files.items : [];
      const fileList = files && files.q === open.q ? rawFiles : rawFiles.filter((i) => i.label.toLowerCase().includes(want));
      return [...fileList, ...appItems(openApps, open.q)];
    }
    if (open.kind === 'hash') return sessionItems(sessions, session, open.q, sessionName);
    const want = open.q.toLowerCase();
    const list: Item[] = [];
    const reload = unlockedClaude(session);
    for (const i of [...(BUILTIN[kind ?? ''] ?? []), ...(project && project.id === session.id ? project.items : []), ...(user && user.id === session.id ? user.items : [])])
      // A project or user file of the same name must not put the command back on a seat that may not have it.
      // OD28-01f: a project or user row stands beside a built-in of the same name (its own hint, no badge, no route);
      // between project and user rows of one section the project's wins.
      if (!list.some((x) => x.src !== 'builtin' && i.src !== 'builtin' && x.sec === i.sec && x.label === i.label) && (reload || !GATED.has(i.label.toLowerCase()))) list.push(i);
    // Name from its start, name anywhere, then description (ticket 371); 3 is no match.
    const at = (name: string) => name.toLowerCase().indexOf(want);
    const rank = (i: Item) => (at(i.label.slice(1)) === 0 ? 0 : at(i.label.slice(1)) > 0 ? 1 : i.description?.toLowerCase().includes(want) ? 2 : 3);
    // OD28-01f: a typed alias that the name does not match shows the command under the alias (`/stats` is `/usage`).
    const named = list.map((i): Item => {
      const alias = want && at(i.label.slice(1)) !== 0 ? i.aliases?.find((a) => at(a) === 0) : undefined;
      return alias ? { ...i, label: `/${alias}`, insert: `/${alias} ` } : i;
    });
    return named.filter((i) => rank(i) < 3).sort((x, y) => SECS.slash.indexOf(x.sec) - SECS.slash.indexOf(y.sec) || rank(x) - rank(y));
  }, [open, files, openApps, project, user, kind, session, sessions]);
  const secs = open ? SECS[open.kind].filter((x) => all.some((i) => i.sec === x)) : [];
  const pills = secs.length > 1 ? (['all', ...secs] as const) : null;
  // A query that leaves the chosen pill's section empty shows every match, never "No match" under hidden pills.
  const active = filter === 'all' || secs.includes(filter) ? filter : 'all';
  const items = useMemo(() => (active === 'all' ? all : all.filter((i) => i.sec === active)), [all, active]);
  useEffect(() => setSel(0), [items]);

  const box = () => root.current?.closest('.cbox');
  const area = () => box()?.querySelector<HTMLTextAreaElement>('textarea:not(.hoff-edit)') ?? null;

  /** Latest values for the textarea listeners, which are attached once per session. */
  const live2 = useRef({ open, items, sel, pills, active });
  live2.current = { open, items, sel, pills, active };

  /** Puts `text` where the trigger was, so the composer's own grow and draft handling (and our refresh) run. */
  const write = (el: HTMLTextAreaElement, o: Open, text: string) => {
    el.value = el.value.slice(0, o.start) + text + el.value.slice(o.end);
    const caret = o.start + text.length;
    el.setSelectionRange(caret, caret);
    el.focus();
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const pick = (item: Item) => {
    const el = area();
    const o = live2.current.open;
    if (!el || !o || !session) return;
    // A file or a session is a chip; the trigger's own text goes.
    if (item.ref) addRef(session.id, item.ref);
    // OD28-01f: a command Nunchiro has its own view for opens it; nothing goes to the agent. OD28-01g: so does one whose
    // composer chip the session has.
    const chip = item.chip && chipOffered(session.id, item.chip) ? item.chip : null;
    const native = !chip && item.opens && item.opens !== 'terminal' ? item.opens : null;
    write(el, o, item.ref || native || chip ? '' : (item.insert ?? ''));
    if (!item.keep) setOpen(null);
    if (native) openNative(native);
    if (chip) openChip(session.id, chip);
  };
  /** ⌘↵ on a session row opens that session; its `#…` leaves this box first. */
  const jump = (item: Item) => {
    const el = area();
    const o = live2.current.open;
    if (!el || !o || item.ref?.kind !== 'session') return;
    write(el, o, '');
    setOpen(null);
    openSession(item.ref.id);
  };

  useEffect(() => {
    const el = area();
    if (!live || !el) return;
    // Bash mode (data-shell) is a shell command: no menu opens in it.
    const refresh = () => {
      if (composing.current) return;
      const o = box()?.hasAttribute('data-shell') ? null : triggerAt(el.value, el.selectionStart);
      setOpen(o && kinds.includes(o.kind) ? o : null);
    };
    let position: PromptPosition | null = null;
    let recalling = false; // a recalled `/x` or `@x` is a past prompt, not a trigger: the next Up stays recall's
    // Ticket 1130 C6: a paste is no trigger: a pasted `claude mcp add … @scope/pkg` line would open the file menu over its
    // own offer row. Typing after the paste still opens it.
    const input = (e: Event) => ((e as InputEvent).inputType === 'insertFromPaste' ? setOpen(null) : !(e as InputEvent).isComposing && !recalling && refresh());
    const start = () => (composing.current = true);
    const end = () => ((composing.current = false), refresh());
    /** Ticket 371: Up and Down over the session's sent prompts; the guards are T3 Code's (useComposerCommandKey.ts). */
    const recall = (e: KeyboardEvent) => {
      const up = e.key === 'ArrowUp';
      if ((!up && e.key !== 'ArrowDown') || e.defaultPrevented || e.shiftKey || e.altKey || e.metaKey || e.ctrlKey) return;
      if (box()?.querySelector('.ichip')) return;
      if ((up ? el.value.slice(0, el.selectionStart) : el.value.slice(el.selectionEnd)).includes('\n')) return;
      const step = stepPromptHistory({ direction: up ? 'backward' : 'forward', entries: promptEntries(session!.id), position, currentPrompt: el.value });
      if (!step) return;
      e.preventDefault();
      position = step.position;
      setOpen(null);
      el.value = step.prompt;
      el.setSelectionRange(step.prompt.length, step.prompt.length);
      recalling = true;
      el.dispatchEvent(new Event('input', { bubbles: true })); // the composer's own grow and draft handling
      recalling = false;
    };
    const key = (e: KeyboardEvent) => {
      const { open: o, items: list, sel: at, pills: tabs, active: now } = live2.current;
      // Hangul and other IME input: Enter, Tab and arrows belong to the composition, never to the menu or recall.
      if (composing.current || e.isComposing || e.keyCode === 229) return;
      if (o) {
        const stop = () => (e.preventDefault(), e.stopPropagation());
        if (e.key === 'Escape') return (stop(), setOpen(null));
        // Tab moves through the filter pills when there are any (design "Variant B"); with one section it picks.
        if (e.key === 'Tab' && tabs && !e.shiftKey) return (stop(), setFilter(tabs[(tabs.indexOf(now as never) + 1) % tabs.length]));
        if (list.length) {
          if (e.key === 'ArrowDown' || e.key === 'ArrowUp') return (stop(), setSel((at + (e.key === 'ArrowDown' ? 1 : list.length - 1)) % list.length));
          if (e.key === 'Enter' && e.metaKey && o.kind === 'hash') return (stop(), jump(list[at]));
          if ((e.key === 'Enter' && !e.shiftKey && !e.metaKey && !e.ctrlKey) || e.key === 'Tab') return (stop(), pick(list[at]));
        }
      }
      recall(e);
    };
    const blur = () => setOpen(null);
    el.addEventListener('input', input);
    el.addEventListener('compositionstart', start);
    el.addEventListener('compositionend', end);
    el.addEventListener('keydown', key);
    el.addEventListener('blur', blur);
    return () => {
      el.removeEventListener('input', input);
      el.removeEventListener('compositionstart', start);
      el.removeEventListener('compositionend', end);
      el.removeEventListener('keydown', key);
      el.removeEventListener('blur', blur);
      setOpen(null);
    };
  }, [live, session?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // The textarea keeps focus, so it carries the combobox state a screen reader reads (as Palette.tsx does for its input).
  const listId = `cmenu-${session?.id}`;
  const shown = open && items.length ? `${listId}-${sel}` : null;
  useEffect(() => {
    const el = area();
    if (!live || !el) return;
    el.setAttribute('role', 'combobox');
    el.setAttribute('aria-haspopup', 'listbox');
    el.setAttribute('aria-expanded', String(!!open));
    if (open) el.setAttribute('aria-controls', listId);
    else el.removeAttribute('aria-controls');
    if (shown) el.setAttribute('aria-activedescendant', shown);
    else el.removeAttribute('aria-activedescendant');
    if (shown) document.getElementById(shown)?.scrollIntoView({ block: 'nearest' });
  }, [live, open, shown, listId]);
  useEffect(() => {
    const el = area();
    return () => ['role', 'aria-haspopup', 'aria-expanded', 'aria-controls', 'aria-activedescendant'].forEach((a) => el?.removeAttribute(a));
  }, [live, session?.id]);

  /** The bottom-row buttons: put the trigger in the text so the same menu opens. */
  const press = (k: 'slash' | 'at') => {
    const el = area();
    if (!el) return;
    el.focus();
    if (box()?.hasAttribute('data-shell')) return; // bash mode: a "/" or "@" there is part of the shell command
    if (k === 'slash') {
      if (el.value.startsWith('/')) return el.setSelectionRange(el.value.search(/\s|$/), el.value.search(/\s|$/));
      if (!el.value) {
        el.value = '/';
        el.dispatchEvent(new Event('input', { bubbles: true }));
      } else setOpen({ kind: 'slash', start: 0, end: 0, q: '' }); // text already there: the pick goes in front of it
      return;
    }
    const at = el.selectionStart;
    const lead = at > 0 && !/\s/.test(el.value[at - 1]) ? ' ' : '';
    el.value = `${el.value.slice(0, at)}${lead}@${el.value.slice(at)}`;
    el.setSelectionRange(at + lead.length + 1, at + lead.length + 1);
    el.dispatchEvent(new Event('input', { bubbles: true }));
  };

  if (!session || !kinds.length) return null;
  const label = open?.kind === 'at' ? t('composer.filesAndApps') : open?.kind === 'hash' ? t('composer.sec.sessions') : t('composer.commands');
  /** A bot's face, or the Lead's for a session that has workers, as the tree draws them (Sidebar `faceOf`). */
  const faceOf = (s: Session) => {
    const bot = botHere(s, team);
    const face = bot?.face ?? (leadSeatMate(s, team) || childTotal(s.children) > 0 || sessions.some((k) => k.parent === s.id && liveKid(k)) ? LEAD_FACE : undefined);
    const drawn = farFace(t, fleet, s, 16) ?? (face && <Face t={t} face={face} name={bot?.name ?? sessionName(s)} eyes={shownStatus(s) === 'working' ? 'work' : 'rest'} size={16} botId={s.teammate} sidecar={bot ? team.faces?.[bot.id] : undefined} />);
    // Hidden from a screen reader, as in the tree: the slot of the row says the state.
    return drawn && <span className="face-slot" aria-hidden="true">{drawn}</span>;
  };
  const slotOf = (s: Session) => ((slot) => <RowSlot state={slot.mark} ms={slot.ms} asks={slot.asks} resumable={slot.resumable} t={t} />)(sessionSlot(s, Date.now()));
  const icon = (it: Item) =>
    it.sec === 'commands' ? <CmdSym /> : it.sec === 'skills' ? <SkillSym /> : it.appRow === 'header' ? <AppIcon iconDataUrl={it.iconDataUrl} size={16} /> : it.kind ? <FileIcon name={it.label} kind={it.kind} /> : it.agent && it.agent.kind !== 'shell' ? faceOf(it.agent) ?? <AgentLogo kind={it.agent.kind} name={it.agent.acp_agent ?? undefined} size={14} /> : null;
  let n = -1;
  return (
    <span className="cmenus" ref={root}>
      {kinds.includes('slash') && (
        <button className="cib" aria-label={t('composer.commands')} title={t('composer.commands')} disabled={!live} onClick={() => press('slash')}>
          /
        </button>
      )}
      <button className="cib" aria-label={t('composer.mention')} title={t('composer.mention')} disabled={!live} onClick={() => press('at')}>
        @
      </button>
      {open && (
        <div className="composer-menu" onMouseDown={(e) => e.preventDefault()}>
          {pills ? (
            <div className="pills" role="tablist" aria-label={label}>
              {pills.map((p) => (
                <button key={p} type="button" role="tab" tabIndex={-1} aria-selected={active === p} className="pill" onClick={() => setFilter(p)}>
                  {p === 'all' ? t('composer.pill.all') : t(SEC_KEY[p])}
                </button>
              ))}
              <span className="cm-hint" aria-hidden="true">
                {t('composer.pill.tab')}
              </span>
            </div>
          ) : (
            open.kind === 'hash' && (
              <div className="pills" aria-hidden="true">
                <span className="cm-hint">{t('composer.openHint')}</span>
              </div>
            )
          )}
          <div id={listId} role="listbox" aria-label={label}>
          {SECS[open.kind].map((sec) => {
            const rows = items.filter((i) => i.sec === sec);
            if (!rows.length) return null;
            return (
              <div key={sec} role="group" aria-label={t(SEC_KEY[sec])}>
                <div className="sec" aria-hidden="true">
                  {t(SEC_KEY[sec])}
                </div>
                {rows.map((it) => {
                  const i = ++n;
                  const opens = it.chip && chipOffered(session.id, it.chip) ? it.chip : it.opens; // OD28-01g
                  return (
                    <div
                      key={it.ref ? `${it.sec}:${refKey(it.ref)}` : `${it.sec}:${it.src ?? ''}:${it.label}`}
                      id={`${listId}-${i}`}
                      role="option"
                      className={`i${it.kid ? ' kid' : ''}${it.appRow === 'header' ? ' app-hdr' : ''}${it.appRow === 'window' ? ' app-win' : ''}`}
                      data-app-row={it.appRow}
                      aria-selected={i === sel}
                      onMouseEnter={() => setSel(i)}
                      onClick={(e) => (e.metaKey && it.ref?.kind === 'session' ? jump(it) : pick(it))}
                    >
                      {icon(it)}
                      {it.appRow ? (
                        <span className="app-lbl" title={it.label}>
                          {it.label}
                        </span>
                      ) : (
                        <span className="nm" title={it.agent && it.label}>{it.label}</span>
                      )}
                      {it.description ? (
                        <span className="d" title={it.description}>
                          {it.description}
                        </span>
                      ) : it.agent ? (
                        <span className="d">{it.agent.project.split('/').filter(Boolean).pop()}</span>
                      ) : (
                        it.hint && <span className="d" title={t(it.hint)}>{t(it.hint)}</span>
                      )}
                      {it.agent && slotOf(it.agent)}
                      {opens && (
                        <span className="cm-opens" data-opens={opens}>
                          {t(OPENS_KEY[opens])}
                        </span>
                      )}
                    </div>
                  );
                })}
              </div>
            );
          })}
          {!items.length && <div className="none">{t('composer.none')}</div>}
          </div>
        </div>
      )}
    </span>
  );
}

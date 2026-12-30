// The Inspector's top block (session-inspector-final.html, owner amendments 2026-12-12): where the session runs, Open in <editor> with a switchable editor, the project's own scripts, and the git block (ref, PR,
// Commit, Changes). Every action goes through what the core already offers: `editor_apps` / `editor.app` /
// `open_in_editor`, the `start` of a shell, `worktree`, `diff_list`, `git_commit` (CommitForm), the PR chip's read.
import { Icon } from '../icons/Icon';
import { kindOfChip } from '../board/prFacts';
import { CANONICAL_KEYS, CODEX_MODES, codexMode } from '../chat/perm-chip';
import { showFiles } from './open';
import { Ico, isLead, tipped } from './Parts';
import type { Team } from '../lead/lead';
import { StrokeIcon } from '../settings/shell/NavIcon';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { Boot, CoreClient } from '../api';
import { readDiffList, useSessionPrChip } from '../chrome/SessionFacts';
import { CommitForm } from '../diff/CommitForm';
import { openDiff, type DiffList } from '../diff/Diff';
import { listState } from '../diff/state';
import { plainError } from '../errors';
import { editorApps, openInEditor } from '../files/open';
import type { Key } from '../i18n';
import { accessLabel, multiMachine, useFleet } from '../machines/fleet';
import { startShell } from '../pane/SidePane';
import { PLAIN } from '../plainText';
import { PrMark, prLook } from '../pr/PrMark';
import { PrView } from '../pr/PrView';
import { pullUrl } from '../chat/PrChip';
import { WhyFix } from '../settings/shell/Row';
import { defineSetting, useCoreFeature, useFeatureSetting } from '../settings/useFeatureSetting';
import { listedName, openSession, type ListedWorktree } from '../tree';
import type { T } from '../tree/state';
import type { Session } from '../types';

const basename = (p: string) => p.replace(/\/+$/, '').split('/').pop() || p;

const PLACED_RULE_KEY: Record<string, Key> = {
  balanced: 'inspector.placedRule.balanced',
  project_pinned: 'inspector.placedRule.project_pinned',
  named: 'inspector.placedRule.named',
  continues: 'inspector.placedRule.continues',
  local_only: 'inspector.placedRule.local_only',
};

/** What a link lets this window do, and what a session may do, on one scale; a mode that is not known is above all. */
const ALLOWS = ['read-only', 'approval-required', 'auto-accept-edits', 'auto', 'full-access'];
const NEEDS: Record<string, number> = { plan: 1, manual: 1, 'accept-edits': 2, auto: 3, 'full-access': 4 };

/** The machine of the session, its mode, and the access of the link when the session is on another Mac; `less`: the link
 *  allows less than the mode. */
function useLink(session: Session, t: T) {
  const fleet = useFleet();
  const many = multiMachine(fleet.machines);
  const at = session.machine ? fleet.machines.find((m) => m.alias === session.machine) : fleet.machines.find((m) => m.local);
  const machine = at?.name || session.machine || t('inspector.thisMac');
  const codex = codexMode(session);
  const mode = session.canonical_mode ? t(CANONICAL_KEYS[session.canonical_mode]) : codex && t(CODEX_MODES[codex]);
  const link = session.machine ? t('inspector.linkAccess', { access: accessLabel(t, at?.access) }) : undefined;
  const less = !!link && ALLOWS.indexOf(at?.access ?? 'approval-required') < (NEEDS[session.canonical_mode ?? codex ?? ''] ?? 4);
  return { many, machine, mode, link, less };
}

/** The limit of the link, for when the machine line that says it is hidden. */
export function LinkLimit({ session, t }: { session: Session; t: T }) {
  const { machine, link, less } = useLink(session, t);
  return less ? <p className="insp-note">{`${machine} · ${link}`}</p> : null;
}

/** Where the session runs: its machine (named only when 2 or more are linked) and permission mode, its folder and why it
 *  runs there. The access of the link stands in the tooltip, and in the line itself when it allows less than the mode. */
export function Location({ session, sessions, team, elsewhere, t }: { session: Session; sessions: Session[]; team: Team; elsewhere: boolean; t: T }) {
  const { many, machine, mode, link, less } = useLink(session, t);
  const rule = session.placed_by && session.placed_by.rule !== 'default_local' ? session.placed_by : null;
  const parent = session.parent ? sessions.find((s) => s.id === session.parent) : undefined;
  const beside = parent && !session.placed_by && (parent.machine ?? '') === (session.machine ?? '') && isLead(team, sessions, parent);
  const why = !many ? null : rule ? (PLACED_RULE_KEY[rule.rule] ? t(PLACED_RULE_KEY[rule.rule], { machine }) : `${t('inspector.placedBy')} ${rule.rule}`) : beside ? t('inspector.besideLead') : null;
  return (
    <div className="insp-loc" aria-label={t('inspector.where')}>
      <div className="insp-line insp-still">
        <span className="insp-loc-line insp-grow" role="group" {...tipped(link)}>
          <Ico>
            <StrokeIcon name="desktop" size={14} />
          </Ico>
          <span className="insp-cut">
            <b>{many ? machine : basename(session.cwd)}</b>
            {[mode, less && link].filter(Boolean).map((word) => (
              <span className="insp-dim" key={String(word)}>{` · ${word}`}</span>
            ))}
          </span>
        </span>
        <button type="button" className="insp-icon" aria-label={t('inspector.showFolder')} data-tip={t('inspector.showFolder')} onClick={() => (elsewhere && openSession(session.id), showFiles())}>
          <Icon name="file-directory" size={14} />
        </button>
      </div>
      <div className="insp-mono insp-path insp-under" title={session.cwd}>
        {session.cwd}
      </div>
      {why && (
        <div className="insp-placed insp-under" role="group" data-placed-rule={rule?.rule} {...tipped(rule?.reason)}>
          {why}
        </div>
      )}
    </div>
  );
}

/** While a popup is open, Escape or a press outside `box` closes it. Listens on the window: WebKit gives a clicked
 *  button no focus, so a key would not reach the popup's own element. */
function useDismiss(open: boolean, close: () => void) {
  const box = useRef<HTMLDivElement>(null);
  const shut = useRef(close);
  shut.current = close;
  // Before the paint: the search box has the focus from the first moment, so the key can come at once.
  useLayoutEffect(() => {
    if (!open) return;
    const away = (e: PointerEvent) => !box.current?.contains(e.target as Node) && shut.current();
    const esc = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.isComposing) return;
      e.preventDefault();
      e.stopPropagation();
      if (box.current?.contains(document.activeElement)) box.current.querySelector<HTMLElement>('[aria-expanded]')?.focus();
      shut.current();
    };
    document.addEventListener('pointerdown', away, true);
    window.addEventListener('keydown', esc, true);
    return () => {
      document.removeEventListener('pointerdown', away, true);
      window.removeEventListener('keydown', esc, true);
    };
  }, [open]);
  return box;
}

/** Short names for the known editors (the core's `open -a` names). */
const SHORT: Record<string, string> = { 'Visual Studio Code': 'VS Code' };
const appName = (a: string) => SHORT[a] ?? a;
/** Opened once with these, never stored as the editor (a file opened later must not go to Finder). */
const SYSTEM = ['Finder', 'Terminal'];

/** Open in <editor> ⌄: the chosen editor is the core's `editor.app` (Settings > General shows the same value). */
export function Editor({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const [app, setApp, refused, retry] = useCoreFeature('editor.app', '', core);
  const [apps, setApps] = useState<string[]>([]);
  const [menu, setMenu] = useState(false);
  const [custom, setCustom] = useState<string | null>(null);
  const [note, setNote] = useState('');
  const closeMenu = () => (setMenu(false), setCustom(null));
  const box = useDismiss(menu, closeMenu);
  useEffect(() => {
    if (session.machine) return;
    let live = true;
    editorApps(core).then(
      (a) => live && setApps(a),
      () => {},
    );
    return () => void (live = false);
  }, [core, session.machine]);
  const far = !!session.machine;
  const open = (once?: string) => {
    setNote('');
    openInEditor(core, session.cwd, undefined, once).catch((e: unknown) => setNote(String((e as Error)?.message ?? e)));
  };
  const pick = (a: string) => (closeMenu(), SYSTEM.includes(a) ? open(a) : void setApp(a));
  const listed = app && !apps.includes(app) ? [...apps, app] : apps;
  return (
    <div className="insp-ide" ref={box}>
      <div className="insp-split">
        <button type="button" className="insp-line insp-grow" disabled={far} onClick={() => open()}>
          <Ico>
            <Icon name="code" size={14} />
          </Ico>
          {app ? t('inspector.openIn', { app: appName(app) }) : t('inspector.openInDefault')}
        </button>
        <button type="button" className="insp-icon" disabled={far} aria-label={t('inspector.pickEditor')} aria-expanded={menu} aria-haspopup="true" onClick={() => (menu ? closeMenu() : setMenu(true))}>
          <Icon name="chevron-down" size={12} />
        </button>
      </div>
      {menu && (
        <div className="insp-pop" role="group" aria-label={t('inspector.pickEditor')}>
          {listed.map((a) => (
            <button type="button" key={a} className="insp-item" aria-pressed={a === app} onClick={() => pick(a)}>
              <span className="insp-grow">{appName(a)}</span>
              <span className="insp-tag">{apps.includes(a) ? t('inspector.installed') : t('inspector.custom')}</span>
            </button>
          ))}
          {SYSTEM.map((a) => (
            <button type="button" key={a} className="insp-item" onClick={() => pick(a)}>
              <span className="insp-grow">{a}</span>
              <span className="insp-tag">{t('inspector.system')}</span>
            </button>
          ))}
          {custom === null ? (
            <button type="button" className="insp-item" onClick={() => setCustom('')}>
              {t('inspector.customApp')}
            </button>
          ) : (
            <form className="insp-form" onSubmit={(e) => (e.preventDefault(), custom.trim() && pick(custom.trim()))}>
              <input {...PLAIN} className="insp-in" aria-label={t('inspector.customApp')} placeholder={t('inspector.customHint')} value={custom} maxLength={64} autoFocus onChange={(e) => setCustom(e.target.value)} />
            </form>
          )}
          <p className="insp-note">{t('inspector.editorSaved')}</p>
        </div>
      )}
      {refused && (
        <p className="insp-note" role="alert" title={refused}>
          {plainError(t, refused)} {retry && <WhyFix label={t('settings.kit.retry')} run={retry} />}
        </p>
      )}
      {note && (
        <p className="insp-note" role="alert">
          {note}
        </p>
      )}
    </div>
  );
}

/** A project's own scripts (name and command), kept with the window's settings, per project folder. */
type Script = { name: string; command: string };
type Scripts = Record<string, Script[]>;
const SCRIPTS_MAX = 20;
const SCRIPTS = defineSetting<Scripts>('inspector.scripts', {}, (v) => {
  if (!v || typeof v !== 'object' || Array.isArray(v)) return undefined;
  const ok = (s: unknown): s is Script => !!s && typeof (s as Script).name === 'string' && typeof (s as Script).command === 'string' && (s as Script).name.length <= 80 && (s as Script).command.length <= 2000;
  return Object.values(v).every((l) => Array.isArray(l) && l.length <= SCRIPTS_MAX && l.every(ok)) ? (v as Scripts) : undefined;
});

/** Saved scripts run in a new shell in the session's folder (the pane's `+ Shell`), typed there as the owner would. */
export function ProjectScripts({ core, session, t }: { core: CoreClient; session: Session; t: T }) {
  const [all, setAll] = useFeatureSetting(SCRIPTS);
  const [edit, setEdit] = useState<{ at: number; name: string; command: string } | null>(null);
  const [note, setNote] = useState('');
  const mine = all[session.project] ?? [];
  const save = (list: Script[]) => setAll({ ...all, [session.project]: list });
  const run = (s: Script) => {
    setNote('');
    void startShell(core, session, (shell) => void core.sendText(shell, `${s.command}\r`).catch(() => setNote(t('inspector.scriptFailed', { name: s.name })))).then((n) => n && setNote(typeof n === 'string' ? n : n.text));
  };
  const commit = () => {
    if (!edit || !edit.name.trim() || !edit.command.trim()) return;
    const next = { name: edit.name.trim(), command: edit.command.trim() };
    save(edit.at < 0 ? [...mine, next] : mine.map((s, i) => (i === edit.at ? next : s)));
    setEdit(null);
  };
  const remote = !!session.machine;
  return (
    <div className="insp-scripts">
      {mine.map((s, i) => (
        <div className="insp-row" key={i} data-script={s.name}>
          <button type="button" className="insp-line insp-grow" disabled={remote} title={s.command} aria-label={t('inspector.runScript', { name: s.name })} onClick={() => run(s)}>
            <Ico>
              <Icon name="triangle-right" size={14} />
            </Ico>
            <span className="insp-mono insp-cut">{s.name}</span>
          </button>
          <button type="button" className="insp-icon" aria-label={t('inspector.editScript', { name: s.name })} onClick={() => setEdit({ at: i, ...s })}>
            <Icon name="pencil" size={12} />
          </button>
        </div>
      ))}
      {edit ? (
        <form className="insp-form" aria-label={t('inspector.scriptForm')} onSubmit={(e) => (e.preventDefault(), commit())}>
          <input {...PLAIN} className="insp-in" aria-label={t('inspector.scriptName')} placeholder={t('inspector.scriptNameHint')} value={edit.name} maxLength={80} onChange={(e) => setEdit({ ...edit, name: e.target.value })} />
          <input {...PLAIN} className="insp-in insp-mono" aria-label={t('inspector.scriptCommand')} placeholder={t('inspector.scriptCommandHint')} value={edit.command} maxLength={2000} onChange={(e) => setEdit({ ...edit, command: e.target.value })} />
          <div className="insp-btns">
            {edit.at >= 0 && (
              <button type="button" className="btn sm" onClick={() => (save(mine.filter((_, i) => i !== edit.at)), setEdit(null))}>
                {t('inspector.remove')}
              </button>
            )}
            <button type="button" className="btn sm" onClick={() => setEdit(null)}>
              {t('inspector.cancel')}
            </button>
            <button type="submit" className="btn p sm">
              {t('inspector.save')}
            </button>
          </div>
        </form>
      ) : mine.length < SCRIPTS_MAX ? (
        <button type="button" className="insp-line insp-add" onClick={() => setEdit({ at: -1, name: '', command: '' })}>
          <Ico>
            <Icon name="plus" size={14} />
          </Ico>
          {t('inspector.addScript')}
        </button>
      ) : (
        <p className="insp-note">{t('inspector.scriptsFull', { n: SCRIPTS_MAX })}</p>
      )}
      {note && (
        <p className="insp-note" role="alert">
          {note}
        </p>
      )}
    </div>
  );
}

/** The session's git facts from `diff_list`: the branch, whether the tree is dirty and the +N −M of its changes.
 *  `dirty` undefined: the core could not read git's status. `gap`: a list that has nothing to compare with, so its
 *  empty files are no "None". `off`: why the core would refuse a commit here (git_write.rs `commit_files`), as the Diff button says it. */
type Git = { branch: string | null; head?: string | null; dirty?: boolean; gap?: DiffList | false; off?: Key; add: number; del: number; files: number };
export function useGit(core: CoreClient, session: Session): [Git | null, () => void] {
  const [git, setGit] = useState<{ id: string; git: Git } | null>(null);
  const [asked, setAsked] = useState(0);
  const refresh = useCallback(() => setAsked((n) => n + 1), []);
  useEffect(() => {
    let live = true;
    const read = () =>
      readDiffList(core, session.id, session.machine, true).then(
        (d) => {
          const off = d.git && (d.git.branch === null ? 'gitActions.why.detached' : d.git.is_default ? 'gitActions.why.defaultBranch' : undefined);
          if (live) setGit({ id: session.id, git: { branch: d.git?.branch ?? null, head: d.git?.head, dirty: d.git?.dirty, gap: !d.files.length && (!d.base || d.base_missing || d.base.kind === 'not_git') && d, off, add: d.files.reduce((n, f) => n + (f.additions ?? 0), 0), del: d.files.reduce((n, f) => n + (f.deletions ?? 0), 0), files: d.files.length } });
        },
        () => {},
      );
    void read();
    const timer = window.setInterval(read, 30_000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [core, session.id, session.machine, asked]);
  return [git && git.id === session.id ? git.git : null, refresh];
}

const PR_WORD: Record<string, Key> = { draft: 'chat.pr.draft', open: 'chat.pr.open', checks_pass: 'chat.pr.checks_pass', checks_fail: 'chat.pr.checks_fail', approved: 'chat.pr.approved', merged: 'chat.pr.merged', closed: 'chat.pr.closed' };

/** Select ref ⌄ (the project's checkout and its worktrees, searchable), the PR row, Commit and Changes. */
export function GitBlock({ core, boot, session, git, refresh, t }: { core: CoreClient; boot: Boot; session: Session; git: Git | null; refresh: () => void; t: T }) {
  const [refs, setRefs] = useState<ListedWorktree[] | null>(null);
  const [q, setQ] = useState('');
  const [committing, setCommitting] = useState(false);
  const [prOpen, setPrOpen] = useState(false);
  const [note, setNote] = useState('');
  const chip = useSessionPrChip(core, boot, session);
  const pr = chip && pullUrl(chip.url);
  const look = chip && kindOfChip(chip);
  const local = !session.machine;
  const refBox = useDismiss(!!refs, () => setRefs(null));
  const toggleRefs = () => {
    if (refs) return setRefs(null);
    setQ('');
    core.worktree({ operation: 'list' }).then(
      (r) => setRefs((r.worktrees ?? []).filter((w) => w.project === session.project && !w.missing)),
      () => setRefs([]),
    );
  };
  const choices = refs && [{ path: session.project, name: basename(session.project), tag: t('inspector.checkout') }, ...refs.map((w) => ({ path: w.path, name: listedName(w) || w.branch, tag: w.branch }))].filter((r) => !q || `${r.name} ${r.tag}`.toLowerCase().includes(q.toLowerCase()));
  const go = (path: string) => {
    setRefs(null);
    if (path === session.cwd) return;
    core.worktree({ operation: 'open', path }).then(
      (r) => r.session && openSession(r.session.id),
      (e: unknown) => setNote(String((e as Error)?.message ?? e)),
    );
  };
  const bare = !!git && !git.branch && !!git.head;
  const commit = bare ? git.head!.slice(0, 9) : '';
  const ref = bare ? t('inspector.noBranch', { commit }) : (git?.branch ?? basename(session.cwd));
  // The comparison first, then git's status; nothing is said about what was not read.
  const changed = git?.gap ? listState(session.id, git.gap, '', t) : git?.dirty ? t('inspector.uncommitted') : git?.dirty === false && !git.files ? t('inspector.noChanges') : null;
  const n = pr ? /\/pull\/(\d+)$/.exec(pr)?.[1] : undefined;
  return (
    <div className="insp-git">
      <div ref={refBox}>
        <button type="button" className="insp-line" disabled={!local} data-git={local && git?.branch ? 'ref' : undefined} aria-expanded={!!refs} aria-label={t('inspector.selectRef')} aria-description={ref} onClick={toggleRefs}>
          <Ico>
            <PrMark shape="branch" />
          </Ico>
          <span className={`${bare ? '' : 'insp-mono '}insp-cut insp-grow`}>
            {/* Without a branch the commit stands out from its words, wherever a language puts it. */}
            {bare ? ref.split(/([0-9a-f]{9})/).map((part, i) => part && <span key={i} className={part === commit ? 'insp-mono' : 'insp-dim'}>{part}</span>) : ref}
          </span>
          <Icon name="chevron-down" size={12} />
        </button>
        {choices && (
          <div className="insp-pop" role="group" aria-label={t('inspector.selectRef')}>
            <input {...PLAIN} className="insp-in" aria-label={t('inspector.searchRefs')} placeholder={t('inspector.searchRefs')} value={q} autoFocus onChange={(e) => setQ(e.target.value)} />
            {choices.map((r) => (
              <button type="button" key={r.path} className="insp-item" aria-pressed={r.path === session.cwd} onClick={() => go(r.path)}>
                <span className="insp-mono insp-cut insp-grow">{r.name}</span>
                <span className="insp-tag">{r.tag}</span>
              </button>
            ))}
            {!choices.length && <p className="insp-note">{t('inspector.noRefs')}</p>}
          </div>
        )}
      </div>
      {chip && look && (
        <button type="button" className="insp-line insp-pr" data-state={chip.state} disabled={!pr} onClick={() => setPrOpen(true)}>
          <Ico>
            <PrMark {...prLook(look.kind, look.checks)} />
          </Ico>
          <span className="insp-mono">{n ? `#${n}` : t('chat.pr.prefix')}</span>
          <span className="insp-grow insp-pr-st">{t(PR_WORD[chip.state] ?? 'chat.pr.open')}</span>
        </button>
      )}
      {prOpen && pr && <PrView url={pr} from={{ id: session.id, shell: session.kind === 'shell' }} t={t} onClose={() => setPrOpen(false)} />}
      {local && committing && git?.dirty && !git.off ? (
        <CommitForm core={core} session={session.id} t={t} onCommitted={() => (setCommitting(false), refresh())} onCancel={() => setCommitting(false)} />
      ) : (
        <button type="button" className="insp-line" data-git={local && git?.dirty && !git.off ? 'commit' : undefined} aria-label={t('gitActions.label.commit')} aria-description={git?.dirty === false ? t('inspector.nothingToCommit') : undefined} disabled={!local || !git?.dirty} aria-disabled={git?.off && 'true'} data-tip={git?.dirty && git.off ? t(git.off, { branch: git.branch ?? '' }) : undefined} onClick={() => git?.off || setCommitting(true)}>
          <Ico>
            <StrokeIcon name="commit" size={14} />
          </Ico>
          <span>{t('gitActions.label.commit')}</span>
          {git?.dirty === false && <span className="insp-dim">{t('inspector.nothingToCommit')}</span>}
        </button>
      )}
      <button type="button" className="insp-line" data-git={git?.files ? 'changes' : undefined} data-tip={(git?.gap && changed) || undefined} onClick={() => openDiff()}>
        <Ico>
          <StrokeIcon name="changes" size={14} />
        </Ico>
        <span className="insp-grow insp-cut">
          {t('inspector.changes')} {changed && <span className="insp-dim">{changed}</span>}
        </span>
        {!!git?.files && (
          <>
            <span className="insp-add-n">+{git.add}</span>
            <span className="insp-del-n">−{git.del}</span>
          </>
        )}
      </button>
      {note && (
        <p className="insp-note" role="alert">
          {note}
        </p>
      )}
    </div>
  );
}

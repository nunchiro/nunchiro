// OD28-01f: the agent CLIs' own `/` commands, one row each, and where each one's answer shows. Sources (2026-12-18):
// - Claude Code 2.1.352: https://code.claude.com/docs/en/commands (the built-in table; bundled skills are not listed
//   here, and neither are rows marked removed, hidden until typed, or open only to some accounts).
// - Codex 0.178.0: codex-rs/tui/src/slash_command.rs at tag rust-v0.178.0 (the popup's enum, release-visible rows; the
//   "DO NOT USE" debug rows left out), its descriptions checked against the installed binary.
// Refresh this table when either CLI's list changes; the CLI is not asked at run time.
//
// `opens` says where the answer shows. Unset: in the chat (Claude writes a local command's text into its transcript,
// and a prompt command is an ordinary turn). 'terminal': the CLI draws a panel or picker, or prints only in its own
// screen, so the chat shows the terminal; the menu says so before the pick. 'usage': Nunchiro has its
// own view, which the pick opens instead of sending the command. OD28-01g: `chip` names the composer chip that answers the
// command in Nunchiro (model, effort); where the session has that chip the pick opens it, else `opens` holds.
import { useEffect, useRef } from 'react';
import type { Key } from '../i18n';
import { openUsagePopover } from '../settings/agents/open';

export type NativeView = 'usage';
export type Opens = 'terminal' | NativeView;
export type Chip = 'model' | 'effort';
export type SlashCommand = { name: string; hint: Key; opens?: Opens; chip?: Chip; aliases?: string[]; /** Only on a Claude seat that may load more tools. */ unlocked?: true; /** A name from an older CLI: the menu does not offer it, a typed one still counts as this command. */ old?: string[] };

type Row = [name: string, opens?: Opens | null, aliases?: string[]];
const T = 'terminal';
const rows = (kind: 'claude' | 'codex', list: Row[]): SlashCommand[] =>
  list.map(([name, opens, aliases]) => ({ name, hint: `composer.cmd.${kind}.${name}` as Key, ...(opens ? { opens } : {}), ...(aliases ? { aliases } : {}) }));

const claude = rows('claude', [
  ['access', T],
  ['add-dir', T],
  ['advisor', T],
  ['agents', T],
  ['artifacts', T],
  ['auto-mode-setup', T],
  ['autocompact', T],
  ['autofix-pr'],
  ['background', null, ['bg']],
  ['branch'],
  ['btw', T],
  ['bug', T, ['share']],
  ['cd'],
  ['changelog', T, ['release-notes']],
  ['chrome', T],
  ['clear', null, ['new', 'reset']],
  ['code-review'],
  ['color'],
  ['compact'],
  ['config', T, ['settings']],
  ['context'],
  ['copy', T],
  ['desktop', T, ['app']],
  ['diff', T],
  ['doctor', T, ['checkup']],
  ['effort', T],
  ['exit', null, ['quit']],
  ['export', T],
  ['fast'],
  ['feedback', T],
  ['focus', T],
  ['fork'],
  ['goal'],
  ['help', T],
  ['hooks', T],
  ['ide', T],
  ['import', T],
  ['init'],
  ['insights'],
  ['install-github-app', T],
  ['install-slack-app', T],
  ['keybindings', T],
  ['list-agents', null, ['peers']],
  ['login', T],
  ['logout', T],
  ['mcp', T],
  ['memory', T],
  ['mobile', T, ['ios', 'android']],
  ['model', T],
  ['notifications', T],
  ['output-style', T],
  ['permissions', T, ['allowed-tools']],
  ['plan'],
  ['plugin', T],
  ['powerup', T],
  ['privacy-settings', T],
  ['project', T],
  ['radio'],
  ['rate-limit-options', T],
  ['recap'],
  ['reload-plugins'],
  ['reload-skills'],
  ['remote-control', T, ['rc']],
  ['remote-env', T],
  ['rename'],
  ['restart', null, ['update']],
  ['resume', T, ['continue']],
  ['review'],
  ['rewind', T, ['checkpoint', 'undo']],
  ['sandbox', T],
  ['schedule', null, ['routines']],
  ['scroll-speed', T],
  ['security-review'],
  ['skill-doctor', T],
  ['skills', T],
  ['status', T],
  ['statusline'],
  ['stickers', T],
  ['stop'],
  ['subtask'],
  ['tags', T],
  ['tasks', T, ['bashes']],
  ['team-onboarding'],
  ['teleport', T, ['tp']],
  ['terminal-setup'],
  ['theme', T],
  ['tui', T],
  ['ultrareview', T],
  ['upgrade'],
  ['usage', 'usage', ['cost', 'stats']],
  ['usage-credits', T],
  ['voice', T],
  ['web-setup'],
  ['workflows', T],
]);
// A locked or read-only seat starts with a fixed set of tools: it is not offered a command that loads more.
for (const c of claude) if (c.name === 'reload-plugins' || c.name === 'reload-skills') c.unlocked = true;

const codex = rows('codex', [
  ['model', T],
  ['presets', T],
  ['daybreak', T],
  ['ide', T],
  ['permissions', T],
  ['keymap', T],
  ['vim', T],
  ['setup-default-sandbox', T],
  ['experimental', T],
  ['approve'],
  ['memories', T],
  ['skills', T],
  ['import', T],
  ['hooks', T],
  ['review', T],
  ['rename', T],
  ['new'],
  ['archive', T],
  ['delete', T],
  ['resume', T],
  ['fork'],
  ['worktree', T],
  ['app', T],
  ['init'],
  ['compact'],
  ['config', T],
  ['recap'],
  ['plan'],
  ['voice', T],
  ['goal'],
  ['persistent'],
  ['agents', T],
  ['dot', T],
  ['side', T, ['btw']],
  ['copy', T],
  ['export', T],
  ['raw', T],
  ['tui', T],
  ['diff', T],
  ['mention', T],
  ['status', T],
  ['daemon', T],
  ['rc', T, ['remote']],
  ['warnings', T],
  ['cd'],
  ['pwd', T, ['cwd']],
  ['usage', 'usage'],
  ['debug-config', T],
  ['title', T],
  ['statusline', T],
  ['theme', T],
  ['pets', T, ['pet']],
  ['mcp', T],
  ['apps', T],
  ['plugins', T],
  ['logout', T],
  ['quit'],
  ['exit'],
  ['feedback', T],
  ['ps', T],
  ['stop', null, ['clean']],
  ['clear'],
  ['subagents', T],
]);

// Codex 0.178 replaced /approvals with /permissions.
for (const c of codex) if (c.name === 'permissions') c.old = ['approvals'];

// Not `/permissions`: in Claude Code it edits tool rules, not the mode the permission chip changes; Codex's chip is read-only.
for (const c of [...claude, ...codex]) if (c.name === 'model' || c.name === 'effort') c.chip = c.name;

export const SLASH_COMMANDS: Record<'claude' | 'codex', SlashCommand[]> = { claude, codex };

/** The badge a row carries: where its answer shows when it is not the chat. */
export const OPENS_KEY: Record<Opens | Chip, Key> = {
  terminal: 'composer.opens.terminal',
  usage: 'composer.opens.usage',
  model: 'composer.opens.model',
  effort: 'composer.opens.effort',
};

/** A whole typed `/name` (or `/alias`) whose built-in Nunchiro has its own view or chip for; null for anything else. */
export function nativeCommand(kind: string, text: string): { name: string; view?: NativeView; chip?: Chip } | null {
  const name = /^\/([\w:-]+)\s*$/.exec(text)?.[1];
  const c = name ? SLASH_COMMANDS[kind as 'claude' | 'codex']?.find((c) => c.name === name || c.aliases?.includes(name)) : undefined;
  const view = c?.opens !== 'terminal' ? c?.opens : undefined;
  return name && (view || c?.chip) ? { name, view, chip: c?.chip } : null;
}

/** Opens Nunchiro's own view for a command instead of sending it. */
export function openNative(view: NativeView): void {
  if (view === 'usage') openUsagePopover();
}

/** OD28-01g: each session's chips that can open now, by `session:chip`. A chip registers its opener (useChipOpener); the
 *  `/` menu and a typed command read it synchronously, so the send decides from one look. */
const CHIPS = new Map<string, { current: (() => void) | null }>();
export const chipOffered = (session: string, chip: Chip) => !!CHIPS.get(`${session}:${chip}`)?.current;
/** Opens the chip's popover as a click on the chip does. */
export const openChip = (session: string, chip: Chip): void => CHIPS.get(`${session}:${chip}`)?.current?.();
/** A chip's side: set the returned `current` to its opener below its early returns, only while a click would open it. */
export function useChipOpener(session: string | undefined, chip: Chip) {
  const run = useRef<(() => void) | null>(null);
  run.current = null;
  useEffect(() => {
    if (!session) return;
    const k = `${session}:${chip}`;
    CHIPS.set(k, run);
    return () => void (CHIPS.get(k) === run && CHIPS.delete(k));
  }, [session, chip]);
  return run;
}

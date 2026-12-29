import { SLASH_COMMANDS } from './slashCommands';

const commandOf = (kind: string, name: string | undefined) =>
  name ? SLASH_COMMANDS[kind as 'claude' | 'codex']?.find((c) => c.name === name || c.aliases?.includes(name) || c.old?.includes(name)) : undefined;

/** A command that opens a panel or a picker in the agent's own terminal: the list of the menu marks it (`opens: 'terminal'`). The
 *  chat cannot show the panel, so a send of one also opens the terminal. Only the bare command: `/model sonnet` sets the model at once. */
export const panelCommand = (kind: string, text: string) => commandOf(kind, /^\/([\w:-]+)\s*$/.exec(text)?.[1])?.opens === 'terminal';

/** A message that the agent takes as a command only when nothing stands before it: its first word is in the agent's list, or it
 *  begins with the "!" of Claude's and Codex's shell mode. `/tmp is full` and a skill's name are ordinary words. */
export const startsCommand = (kind: string, text: string) => !!commandOf(kind, /^\/([\w:-]+)(?:\s|$)/.exec(text)?.[1]) || ((kind === 'claude' || kind === 'codex') && text.startsWith('!'));

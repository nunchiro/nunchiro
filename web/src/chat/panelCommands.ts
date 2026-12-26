// Slash commands that open a panel or a picker inside the agent's own terminal (Claude's `/model` picker, its settings,
// `/rewind`; Codex's `/approvals`). The chat cannot show those panels, so a send of one also opens the session's
// terminal in the side slot, where its choices are made. Only the bare command: `/model sonnet` sets the model at once.
const PANELS: Record<string, ReadonlySet<string>> = {
  claude: new Set(['add-dir', 'agents', 'config', 'doctor', 'help', 'hooks', 'ide', 'login', 'logout', 'mcp', 'memory', 'model', 'permissions', 'plugin', 'resume', 'rewind', 'settings', 'status']),
  codex: new Set(['approvals', 'config', 'model', 'resume', 'review']),
};

export function panelCommand(kind: string, text: string) {
  const m = /^\/([\w:-]+)\s*$/.exec(text);
  return !!m && !!PANELS[kind]?.has(m[1]);
}

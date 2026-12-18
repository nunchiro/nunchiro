// OD28-01f: the slash menu's command rows added by the audit (chat/slashCommands.ts) and its "opens" badges.
// English only until the language pass (ticket 1035).
declare module '../index' {
  interface AreaKeys {
    "composer.opens.terminal": true;
    "composer.opens.usage": true;
    "composer.opens.settings": true;
    "composer.opens.model": true;
    "composer.opens.effort": true;
    "composer.opens.mode": true;
    "composer.cmd.claude.access": true;
    "composer.cmd.claude.advisor": true;
    "composer.cmd.claude.artifacts": true;
    "composer.cmd.claude.auto-mode-setup": true;
    "composer.cmd.claude.autocompact": true;
    "composer.cmd.claude.autofix-pr": true;
    "composer.cmd.claude.background": true;
    "composer.cmd.claude.branch": true;
    "composer.cmd.claude.bug": true;
    "composer.cmd.claude.cd": true;
    "composer.cmd.claude.changelog": true;
    "composer.cmd.claude.chrome": true;
    "composer.cmd.claude.color": true;
    "composer.cmd.claude.copy": true;
    "composer.cmd.claude.desktop": true;
    "composer.cmd.claude.diff": true;
    "composer.cmd.claude.effort": true;
    "composer.cmd.claude.exit": true;
    "composer.cmd.claude.export": true;
    "composer.cmd.claude.fast": true;
    "composer.cmd.claude.feedback": true;
    "composer.cmd.claude.focus": true;
    "composer.cmd.claude.fork": true;
    "composer.cmd.claude.goal": true;
    "composer.cmd.claude.ide": true;
    "composer.cmd.claude.import": true;
    "composer.cmd.claude.insights": true;
    "composer.cmd.claude.install-github-app": true;
    "composer.cmd.claude.install-slack-app": true;
    "composer.cmd.claude.keybindings": true;
    "composer.cmd.claude.list-agents": true;
    "composer.cmd.claude.login": true;
    "composer.cmd.claude.logout": true;
    "composer.cmd.claude.mobile": true;
    "composer.cmd.claude.notifications": true;
    "composer.cmd.claude.output-style": true;
    "composer.cmd.claude.plan": true;
    "composer.cmd.claude.plugin": true;
    "composer.cmd.claude.powerup": true;
    "composer.cmd.claude.privacy-settings": true;
    "composer.cmd.claude.project": true;
    "composer.cmd.claude.radio": true;
    "composer.cmd.claude.rate-limit-options": true;
    "composer.cmd.claude.recap": true;
    "composer.cmd.claude.reload-skills": true;
    "composer.cmd.claude.remote-control": true;
    "composer.cmd.claude.remote-env": true;
    "composer.cmd.claude.rename": true;
    "composer.cmd.claude.restart": true;
    "composer.cmd.claude.sandbox": true;
    "composer.cmd.claude.schedule": true;
    "composer.cmd.claude.scroll-speed": true;
    "composer.cmd.claude.skill-doctor": true;
    "composer.cmd.claude.skills": true;
    "composer.cmd.claude.statusline": true;
    "composer.cmd.claude.stickers": true;
    "composer.cmd.claude.stop": true;
    "composer.cmd.claude.subtask": true;
    "composer.cmd.claude.tags": true;
    "composer.cmd.claude.tasks": true;
    "composer.cmd.claude.team-onboarding": true;
    "composer.cmd.claude.teleport": true;
    "composer.cmd.claude.terminal-setup": true;
    "composer.cmd.claude.theme": true;
    "composer.cmd.claude.tui": true;
    "composer.cmd.claude.ultrareview": true;
    "composer.cmd.claude.upgrade": true;
    "composer.cmd.claude.usage": true;
    "composer.cmd.claude.usage-credits": true;
    "composer.cmd.claude.voice": true;
    "composer.cmd.claude.web-setup": true;
    "composer.cmd.claude.workflows": true;
    "composer.cmd.codex.presets": true;
    "composer.cmd.codex.daybreak": true;
    "composer.cmd.codex.ide": true;
    "composer.cmd.codex.permissions": true;
    "composer.cmd.codex.keymap": true;
    "composer.cmd.codex.vim": true;
    "composer.cmd.codex.setup-default-sandbox": true;
    "composer.cmd.codex.experimental": true;
    "composer.cmd.codex.approve": true;
    "composer.cmd.codex.memories": true;
    "composer.cmd.codex.skills": true;
    "composer.cmd.codex.import": true;
    "composer.cmd.codex.hooks": true;
    "composer.cmd.codex.rename": true;
    "composer.cmd.codex.archive": true;
    "composer.cmd.codex.delete": true;
    "composer.cmd.codex.resume": true;
    "composer.cmd.codex.worktree": true;
    "composer.cmd.codex.app": true;
    "composer.cmd.codex.config": true;
    "composer.cmd.codex.recap": true;
    "composer.cmd.codex.plan": true;
    "composer.cmd.codex.voice": true;
    "composer.cmd.codex.goal": true;
    "composer.cmd.codex.persistent": true;
    "composer.cmd.codex.agents": true;
    "composer.cmd.codex.dot": true;
    "composer.cmd.codex.side": true;
    "composer.cmd.codex.copy": true;
    "composer.cmd.codex.export": true;
    "composer.cmd.codex.raw": true;
    "composer.cmd.codex.tui": true;
    "composer.cmd.codex.daemon": true;
    "composer.cmd.codex.rc": true;
    "composer.cmd.codex.warnings": true;
    "composer.cmd.codex.cd": true;
    "composer.cmd.codex.pwd": true;
    "composer.cmd.codex.usage": true;
    "composer.cmd.codex.debug-config": true;
    "composer.cmd.codex.title": true;
    "composer.cmd.codex.statusline": true;
    "composer.cmd.codex.theme": true;
    "composer.cmd.codex.pets": true;
    "composer.cmd.codex.apps": true;
    "composer.cmd.codex.plugins": true;
    "composer.cmd.codex.logout": true;
    "composer.cmd.codex.quit": true;
    "composer.cmd.codex.exit": true;
    "composer.cmd.codex.feedback": true;
    "composer.cmd.codex.ps": true;
    "composer.cmd.codex.stop": true;
    "composer.cmd.codex.clear": true;
    "composer.cmd.codex.subagents": true;
  }
}

export const en = {
  "composer.opens.terminal": "Opens terminal",
  "composer.opens.usage": "Opens Usage",
  "composer.opens.settings": "Opens Settings",
  "composer.opens.model": "Opens model picker",
  "composer.opens.effort": "Opens effort picker",
  "composer.opens.mode": "Opens permission modes",
  "composer.cmd.claude.access": "Verification programs",
  "composer.cmd.claude.advisor": "Advisor model",
  "composer.cmd.claude.artifacts": "Attach an artifact",
  "composer.cmd.claude.auto-mode-setup": "Set up auto mode",
  "composer.cmd.claude.autocompact": "Auto-compact window",
  "composer.cmd.claude.autofix-pr": "Fix the PR when CI fails",
  "composer.cmd.claude.background": "Run in the background",
  "composer.cmd.claude.branch": "Branch the conversation",
  "composer.cmd.claude.bug": "Report a bug",
  "composer.cmd.claude.cd": "Change the working directory",
  "composer.cmd.claude.changelog": "Release notes",
  "composer.cmd.claude.chrome": "Claude in Chrome settings",
  "composer.cmd.claude.color": "Prompt bar color",
  "composer.cmd.claude.copy": "Copy the last response",
  "composer.cmd.claude.desktop": "Continue in the Desktop app",
  "composer.cmd.claude.diff": "Review the changes",
  "composer.cmd.claude.effort": "Effort level",
  "composer.cmd.claude.exit": "Exit Claude Code",
  "composer.cmd.claude.export": "Export the conversation",
  "composer.cmd.claude.fast": "Fast mode on or off",
  "composer.cmd.claude.feedback": "Send feedback",
  "composer.cmd.claude.focus": "Focus view",
  "composer.cmd.claude.fork": "Fork into a background session",
  "composer.cmd.claude.goal": "Set a goal",
  "composer.cmd.claude.ide": "IDE integrations",
  "composer.cmd.claude.import": "Import from another agent",
  "composer.cmd.claude.insights": "Session insights report",
  "composer.cmd.claude.install-github-app": "Install the GitHub app",
  "composer.cmd.claude.install-slack-app": "Install the Slack app",
  "composer.cmd.claude.keybindings": "Keyboard shortcuts file",
  "composer.cmd.claude.list-agents": "List agents to message",
  "composer.cmd.claude.login": "Sign in",
  "composer.cmd.claude.logout": "Sign out",
  "composer.cmd.claude.mobile": "Get the mobile app",
  "composer.cmd.claude.notifications": "Session notifications",
  "composer.cmd.claude.output-style": "Output style",
  "composer.cmd.claude.plan": "Plan before working",
  "composer.cmd.claude.plugin": "Manage plugins",
  "composer.cmd.claude.powerup": "Feature lessons",
  "composer.cmd.claude.privacy-settings": "Privacy settings",
  "composer.cmd.claude.project": "claude.ai Project for usage reports",
  "composer.cmd.claude.radio": "Open Claude FM",
  "composer.cmd.claude.rate-limit-options": "Options at a usage limit",
  "composer.cmd.claude.recap": "One-line session summary",
  "composer.cmd.claude.reload-skills": "Load skill changes",
  "composer.cmd.claude.remote-control": "Remote Control",
  "composer.cmd.claude.remote-env": "Cloud environment",
  "composer.cmd.claude.rename": "Rename the session",
  "composer.cmd.claude.restart": "Restart and apply an update",
  "composer.cmd.claude.sandbox": "Sandbox mode",
  "composer.cmd.claude.schedule": "Cloud scheduled tasks",
  "composer.cmd.claude.scroll-speed": "Scroll speed",
  "composer.cmd.claude.skill-doctor": "Skill costs and use",
  "composer.cmd.claude.skills": "List skills",
  "composer.cmd.claude.statusline": "Configure the status line",
  "composer.cmd.claude.stickers": "Stickers",
  "composer.cmd.claude.stop": "Stop a background session",
  "composer.cmd.claude.subtask": "Fork a subagent",
  "composer.cmd.claude.tags": "Usage report tags",
  "composer.cmd.claude.tasks": "Background work",
  "composer.cmd.claude.team-onboarding": "Team onboarding guide",
  "composer.cmd.claude.teleport": "Pull in a cloud session",
  "composer.cmd.claude.terminal-setup": "Shift+Enter key setup",
  "composer.cmd.claude.theme": "Color theme",
  "composer.cmd.claude.tui": "Terminal renderer",
  "composer.cmd.claude.ultrareview": "Deep cloud code review",
  "composer.cmd.claude.upgrade": "Upgrade the plan",
  "composer.cmd.claude.usage": "Plan usage limits",
  "composer.cmd.claude.usage-credits": "Usage credits",
  "composer.cmd.claude.voice": "Voice dictation",
  "composer.cmd.claude.web-setup": "Connect GitHub for cloud sessions",
  "composer.cmd.claude.workflows": "Workflow progress",
  "composer.cmd.codex.presets": "Saved prompts and commands",
  "composer.cmd.codex.daybreak": "Daybreak on or off",
  "composer.cmd.codex.ide": "Context from your IDE",
  "composer.cmd.codex.permissions": "What Codex may do",
  "composer.cmd.codex.keymap": "Remap shortcuts",
  "composer.cmd.codex.vim": "Vim mode",
  "composer.cmd.codex.setup-default-sandbox": "Set up the elevated sandbox",
  "composer.cmd.codex.experimental": "Experimental features",
  "composer.cmd.codex.approve": "Retry an auto-review denial",
  "composer.cmd.codex.memories": "Memory settings",
  "composer.cmd.codex.skills": "Skills",
  "composer.cmd.codex.import": "Import from Claude Code",
  "composer.cmd.codex.hooks": "Lifecycle hooks",
  "composer.cmd.codex.rename": "Rename the thread",
  "composer.cmd.codex.archive": "Archive the session",
  "composer.cmd.codex.delete": "Delete the session",
  "composer.cmd.codex.resume": "Resume a saved chat",
  "composer.cmd.codex.worktree": "Continue in a new worktree",
  "composer.cmd.codex.app": "Continue in the Desktop app",
  "composer.cmd.codex.config": "Preferences",
  "composer.cmd.codex.recap": "Summarize the conversation now",
  "composer.cmd.codex.plan": "Plan mode",
  "composer.cmd.codex.voice": "Voice",
  "composer.cmd.codex.goal": "Goal for a long task",
  "composer.cmd.codex.persistent": "Persistent mode",
  "composer.cmd.codex.agents": "Agent command center",
  "composer.cmd.codex.dot": "Dot conversation",
  "composer.cmd.codex.side": "Side conversation",
  "composer.cmd.codex.copy": "Copy the last response",
  "composer.cmd.codex.export": "Export as Markdown",
  "composer.cmd.codex.raw": "Raw scrollback mode",
  "composer.cmd.codex.tui": "Terminal mode for next launch",
  "composer.cmd.codex.daemon": "Background server",
  "composer.cmd.codex.rc": "Remote control",
  "composer.cmd.codex.warnings": "Warnings and diagnostics",
  "composer.cmd.codex.cd": "Change the working directory",
  "composer.cmd.codex.pwd": "Show the working directory",
  "composer.cmd.codex.usage": "Account usage",
  "composer.cmd.codex.debug-config": "Config layers",
  "composer.cmd.codex.title": "Terminal title items",
  "composer.cmd.codex.statusline": "Status line items",
  "composer.cmd.codex.theme": "Syntax theme",
  "composer.cmd.codex.pets": "Terminal pet",
  "composer.cmd.codex.apps": "Manage apps",
  "composer.cmd.codex.plugins": "Browse plugins",
  "composer.cmd.codex.logout": "Sign out",
  "composer.cmd.codex.quit": "Exit Codex",
  "composer.cmd.codex.exit": "Exit Codex",
  "composer.cmd.codex.feedback": "Send logs",
  "composer.cmd.codex.ps": "Background terminals",
  "composer.cmd.codex.stop": "Stop background terminals",
  "composer.cmd.codex.clear": "Clear and start a new chat",
  "composer.cmd.codex.subagents": "Switch subagents",
};

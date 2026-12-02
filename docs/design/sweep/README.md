# Themes sweep (kept)

Every page and view of the window, shot in the Nunchiro Dark and Nunchiro Light themes at 1440 x 900 by
`web/tests/themes-sweep.spec.ts` (run: in `web/`, `PW_OPT_IN=shots pnpm exec playwright test tests/themes-sweep.spec.ts
--project=shots`; it writes PNGs to `.scratch/sweep`). Kept here as WebP at 1200 px wide. Before each shot the
machine's own paths read `~`. Settings pages longer than one screen have `-2`, `-3` parts. 228 pages and states per
theme.

`contrast-dark.txt` and `contrast-light.txt` are the sweep's own scan: text under 4.5:1 on its background in that
shot (page, ratio, colours, element, text). `fixes/` holds the before and after crops of the defects fixed with this
sweep.

## Pages added since mid-November (32)

| Page | Dark | Light |
|---|---|---|
| accounts-acp-signin | [dark](dark/accounts-acp-signin.webp) | [light](light/accounts-acp-signin.webp) |
| accounts-acp-signing-in | [dark](dark/accounts-acp-signing-in.webp) | [light](light/accounts-acp-signing-in.webp) |
| accounts-add | [dark](dark/accounts-add.webp) | [light](light/accounts-add.webp) |
| accounts-claude | [dark](dark/accounts-claude.webp) | [light](light/accounts-claude.webp) |
| bots-lead-header | [dark](dark/bots-lead-header.webp) | [light](light/bots-lead-header.webp) |
| bots-memory | [dark](dark/bots-memory.webp) | [light](light/bots-memory.webp) |
| bots-memory-keep | [dark](dark/bots-memory-keep.webp) | [light](light/bots-memory-keep.webp) |
| bots-new | [dark](dark/bots-new.webp) | [light](light/bots-new.webp) |
| bots-page | [dark](dark/bots-page.webp) | [light](light/bots-page.webp) |
| bots-page-models | [dark](dark/bots-page-models.webp) | [light](light/bots-page-models.webp) |
| bots-roster | [dark](dark/bots-roster.webp) | [light](light/bots-roster.webp) |
| dialog-new-tab-agent-kinds | [dark](dark/dialog-new-tab-agent-kinds.webp) | [light](light/dialog-new-tab-agent-kinds.webp) |
| digest | [dark](dark/digest.webp) | [light](light/digest.webp) |
| git-actions | [dark](dark/git-actions.webp) | [light](light/git-actions.webp) |
| history-side | [dark](dark/history-side.webp) | [light](light/history-side.webp) |
| plugins-browse | [dark](dark/plugins-browse.webp) | [light](light/plugins-browse.webp) |
| plugins-installed | [dark](dark/plugins-installed.webp) | [light](light/plugins-installed.webp) |
| pr-chip | [dark](dark/pr-chip.webp) | [light](light/pr-chip.webp) |
| pr-issue | [dark](dark/pr-issue.webp) | [light](light/pr-issue.webp) |
| pr-issues | [dark](dark/pr-issues.webp) | [light](light/pr-issues.webp) |
| pr-list | [dark](dark/pr-list.webp) | [light](light/pr-list.webp) |
| pr-view | [dark](dark/pr-view.webp) | [light](light/pr-view.webp) |
| pr-view-off | [dark](dark/pr-view-off.webp) | [light](light/pr-view-off.webp) |
| project-notes | [dark](dark/project-notes.webp) | [light](light/project-notes.webp) |
| schedules-form | [dark](dark/schedules-form.webp) | [light](light/schedules-form.webp) |
| schedules-widget | [dark](dark/schedules-widget.webp) | [light](light/schedules-widget.webp) |
| state-git-actions-hover | [dark](dark/state-git-actions-hover.webp) | [light](light/state-git-actions-hover.webp) |
| team-side | [dark](dark/team-side.webp) | [light](light/team-side.webp) |
| team-wide | [dark](dark/team-wide.webp) | [light](light/team-wide.webp) |
| triggers | [dark](dark/triggers.webp) | [light](light/triggers.webp) |
| triggers-empty | [dark](dark/triggers-empty.webp) | [light](light/triggers-empty.webp) |
| triggers-form | [dark](dark/triggers-form.webp) | [light](light/triggers-form.webp) |

## Views, empty states and dialogs added after them (27)

| Page | Dark | Light |
|---|---|---|
| browser-tab | [dark](dark/browser-tab.webp) | [light](light/browser-tab.webp) |
| context-widget | [dark](dark/context-widget.webp) | [light](light/context-widget.webp) |
| context-widget-breakdown | [dark](dark/context-widget-breakdown.webp) | [light](light/context-widget-breakdown.webp) |
| decision-peek | [dark](dark/decision-peek.webp) | [light](light/decision-peek.webp) |
| dialog-full-question | [dark](dark/dialog-full-question.webp) | [light](light/dialog-full-question.webp) |
| dialog-go-to-file | [dark](dark/dialog-go-to-file.webp) | [light](light/dialog-go-to-file.webp) |
| dialog-move-to-group | [dark](dark/dialog-move-to-group.webp) | [light](light/dialog-move-to-group.webp) |
| dialog-new-group | [dark](dark/dialog-new-group.webp) | [light](light/dialog-new-group.webp) |
| dialog-projects-by-status | [dark](dark/dialog-projects-by-status.webp) | [light](light/dialog-projects-by-status.webp) |
| dialog-push | [dark](dark/dialog-push.webp) | [light](light/dialog-push.webp) |
| dialog-rename-project | [dark](dark/dialog-rename-project.webp) | [light](light/dialog-rename-project.webp) |
| dialog-running-sessions | [dark](dark/dialog-running-sessions.webp) | [light](light/dialog-running-sessions.webp) |
| dialog-setup-script | [dark](dark/dialog-setup-script.webp) | [light](light/dialog-setup-script.webp) |
| dialog-stop | [dark](dark/dialog-stop.webp) | [light](light/dialog-stop.webp) |
| digest-empty | [dark](dark/digest-empty.webp) | [light](light/digest-empty.webp) |
| done-popover | [dark](dark/done-popover.webp) | [light](light/done-popover.webp) |
| history-tab | [dark](dark/history-tab.webp) | [light](light/history-tab.webp) |
| home-group | [dark](dark/home-group.webp) | [light](light/home-group.webp) |
| image-viewer | [dark](dark/image-viewer.webp) | [light](light/image-viewer.webp) |
| imported-chat | [dark](dark/imported-chat.webp) | [light](light/imported-chat.webp) |
| key-sheet | [dark](dark/key-sheet.webp) | [light](light/key-sheet.webp) |
| knock-popover | [dark](dark/knock-popover.webp) | [light](light/knock-popover.webp) |
| night-tidy-card | [dark](dark/night-tidy-card.webp) | [light](light/night-tidy-card.webp) |
| pr-issues-empty | [dark](dark/pr-issues-empty.webp) | [light](light/pr-issues-empty.webp) |
| project-notes-empty | [dark](dark/project-notes-empty.webp) | [light](light/project-notes-empty.webp) |
| room-view | [dark](dark/room-view.webp) | [light](light/room-view.webp) |
| usage-popover | [dark](dark/usage-popover.webp) | [light](light/usage-popover.webp) |

## Every other page and state (77)

| Page | Dark | Light |
|---|---|---|
| artifacts | [dark](dark/artifacts.webp) | [light](light/artifacts.webp) |
| board | [dark](dark/board.webp) | [light](light/board.webp) |
| board-card-editor | [dark](dark/board-card-editor.webp) | [light](light/board-card-editor.webp) |
| board-widget-editor | [dark](dark/board-widget-editor.webp) | [light](light/board-widget-editor.webp) |
| chat | [dark](dark/chat.webp) | [light](light/chat.webp) |
| chat-edit | [dark](dark/chat-edit.webp) | [light](light/chat-edit.webp) |
| chat-late | [dark](dark/chat-late.webp) | [light](light/chat-late.webp) |
| chat-mid | [dark](dark/chat-mid.webp) | [light](light/chat-mid.webp) |
| chat-thinking | [dark](dark/chat-thinking.webp) | [light](light/chat-thinking.webp) |
| chat-tools | [dark](dark/chat-tools.webp) | [light](light/chat-tools.webp) |
| chat-top | [dark](dark/chat-top.webp) | [light](light/chat-top.webp) |
| composer | [dark](dark/composer.webp) | [light](light/composer.webp) |
| composer-menu-effort | [dark](dark/composer-menu-effort.webp) | [light](light/composer-menu-effort.webp) |
| composer-menu-file | [dark](dark/composer-menu-file.webp) | [light](light/composer-menu-file.webp) |
| composer-menu-model | [dark](dark/composer-menu-model.webp) | [light](light/composer-menu-model.webp) |
| composer-menu-permission | [dark](dark/composer-menu-permission.webp) | [light](light/composer-menu-permission.webp) |
| composer-menu-slash | [dark](dark/composer-menu-slash.webp) | [light](light/composer-menu-slash.webp) |
| crash-screen | [dark](dark/crash-screen.webp) | [light](light/crash-screen.webp) |
| decision-card | [dark](dark/decision-card.webp) | [light](light/decision-card.webp) |
| decision-deny-instruction | [dark](dark/decision-deny-instruction.webp) | [light](light/decision-deny-instruction.webp) |
| dialog-add-project | [dark](dark/dialog-add-project.webp) | [light](light/dialog-add-project.webp) |
| dialog-clone | [dark](dark/dialog-clone.webp) | [light](light/dialog-clone.webp) |
| dialog-close-notice | [dark](dark/dialog-close-notice.webp) | [light](light/dialog-close-notice.webp) |
| dialog-discard | [dark](dark/dialog-discard.webp) | [light](light/dialog-discard.webp) |
| dialog-new-project | [dark](dark/dialog-new-project.webp) | [light](light/dialog-new-project.webp) |
| dialog-new-session | [dark](dark/dialog-new-session.webp) | [light](light/dialog-new-session.webp) |
| dialog-new-worktree | [dark](dark/dialog-new-worktree.webp) | [light](light/dialog-new-worktree.webp) |
| dialog-quit | [dark](dark/dialog-quit.webp) | [light](light/dialog-quit.webp) |
| dialog-tidy | [dark](dark/dialog-tidy.webp) | [light](light/dialog-tidy.webp) |
| diff | [dark](dark/diff.webp) | [light](light/diff.webp) |
| diff-split | [dark](dark/diff-split.webp) | [light](light/diff-split.webp) |
| files-html | [dark](dark/files-html.webp) | [light](light/files-html.webp) |
| files-markdown | [dark](dark/files-markdown.webp) | [light](light/files-markdown.webp) |
| files-markdown-source | [dark](dark/files-markdown-source.webp) | [light](light/files-markdown-source.webp) |
| files-markup | [dark](dark/files-markup.webp) | [light](light/files-markup.webp) |
| files-text | [dark](dark/files-text.webp) | [light](light/files-text.webp) |
| files-tree | [dark](dark/files-tree.webp) | [light](light/files-tree.webp) |
| firstrun-import | [dark](dark/firstrun-import.webp) | [light](light/firstrun-import.webp) |
| firstrun-import-found | [dark](dark/firstrun-import-found.webp) | [light](light/firstrun-import-found.webp) |
| firstrun-import-hits | [dark](dark/firstrun-import-hits.webp) | [light](light/firstrun-import-hits.webp) |
| landing | [dark](dark/landing.webp) | [light](light/landing.webp) |
| onboarding-assistant | [dark](dark/onboarding-assistant.webp) | [light](light/onboarding-assistant.webp) |
| onboarding-keys | [dark](dark/onboarding-keys.webp) | [light](light/onboarding-keys.webp) |
| onboarding-look | [dark](dark/onboarding-look.webp) | [light](light/onboarding-look.webp) |
| onboarding-notify | [dark](dark/onboarding-notify.webp) | [light](light/onboarding-notify.webp) |
| onboarding-project | [dark](dark/onboarding-project.webp) | [light](light/onboarding-project.webp) |
| onboarding-providers | [dark](dark/onboarding-providers.webp) | [light](light/onboarding-providers.webp) |
| onboarding-session | [dark](dark/onboarding-session.webp) | [light](light/onboarding-session.webp) |
| onboarding-skills | [dark](dark/onboarding-skills.webp) | [light](light/onboarding-skills.webp) |
| pairing | [dark](dark/pairing.webp) | [light](light/pairing.webp) |
| pairing-code | [dark](dark/pairing-code.webp) | [light](light/pairing-code.webp) |
| pairing-unreachable | [dark](dark/pairing-unreachable.webp) | [light](light/pairing-unreachable.webp) |
| palette | [dark](dark/palette.webp) | [light](light/palette.webp) |
| permission-sheet | [dark](dark/permission-sheet.webp) | [light](light/permission-sheet.webp) |
| search-empty | [dark](dark/search-empty.webp) | [light](light/search-empty.webp) |
| search-hits | [dark](dark/search-hits.webp) | [light](light/search-hits.webp) |
| side-browser | [dark](dark/side-browser.webp) | [light](light/side-browser.webp) |
| side-terminal | [dark](dark/side-terminal.webp) | [light](light/side-terminal.webp) |
| state-chat-row-hover | [dark](dark/state-chat-row-hover.webp) | [light](light/state-chat-row-hover.webp) |
| state-discard-hover | [dark](dark/state-discard-hover.webp) | [light](light/state-discard-hover.webp) |
| state-menu-item-hover | [dark](dark/state-menu-item-hover.webp) | [light](light/state-menu-item-hover.webp) |
| state-menu-project | [dark](dark/state-menu-project.webp) | [light](light/state-menu-project.webp) |
| state-onboarding-step-hover | [dark](dark/state-onboarding-step-hover.webp) | [light](light/state-onboarding-step-hover.webp) |
| state-palette-hover | [dark](dark/state-palette-hover.webp) | [light](light/state-palette-hover.webp) |
| state-search-hit-hover | [dark](dark/state-search-hit-hover.webp) | [light](light/state-search-hit-hover.webp) |
| state-tab-hover | [dark](dark/state-tab-hover.webp) | [light](light/state-tab-hover.webp) |
| state-tab-key-focus | [dark](dark/state-tab-key-focus.webp) | [light](light/state-tab-key-focus.webp) |
| state-tree-focus | [dark](dark/state-tree-focus.webp) | [light](light/state-tree-focus.webp) |
| state-tree-project-hover | [dark](dark/state-tree-project-hover.webp) | [light](light/state-tree-project-hover.webp) |
| state-tree-row-hover | [dark](dark/state-tree-row-hover.webp) | [light](light/state-tree-row-hover.webp) |
| state-widget-library-hover | [dark](dark/state-widget-library-hover.webp) | [light](light/state-widget-library-hover.webp) |
| tabs | [dark](dark/tabs.webp) | [light](light/tabs.webp) |
| terminal-tab | [dark](dark/terminal-tab.webp) | [light](light/terminal-tab.webp) |
| tree | [dark](dark/tree.webp) | [light](light/tree.webp) |
| tree-decision-line | [dark](dark/tree-decision-line.webp) | [light](light/tree-decision-line.webp) |
| widget-library | [dark](dark/widget-library.webp) | [light](light/widget-library.webp) |
| window | [dark](dark/window.webp) | [light](light/window.webp) |

## Phase 3 surfaces, dark and light (92)

Phase 4 re-shot the Settings shell, Accounts & Models, Machines and the folder-trust question after the Phase 3 pull
requests (#400, #405, #402, #408, #399). Settings is five sections; each page is a fold inside one, shot as
`settings-<section>-<page>` (`settings-<section>` is the section as it opens). Accounts & Models: the one Provider,
Model and Thinking picker with Antigravity not yet approved and approved, and the pinned Antigravity row. Machines: the
four access levels, project folders (edit and error), the four-step pair flow, Safety & Trust's paired machines, and New
tab's Run on. The scenes named `accounts-*`, `machines-*`, `safety-*` and `folder-trust-*` also fail the test on any
text under 4.5:1 or any clipped, escaping or overlapping control inside Settings (`clean` in the spec). Contrast lines in these shots repeat pairs this file already listed, none is new: the crossed-out key hints in
Keyboard (`settings-general-keys-13`, the pair of `onboarding-keys`) and "needs you" on the light folder-trust shots
(the pair of `tree-decision-line`). The old
`settings-NN-<page>` shots of the 22-page list are gone with that list.

| Page | Dark | Light |
|---|---|---|
| accounts-antigravity-approved | [dark](dark/accounts-antigravity-approved.webp) | [light](light/accounts-antigravity-approved.webp) |
| accounts-antigravity-pinned | [dark](dark/accounts-antigravity-pinned.webp) | [light](light/accounts-antigravity-pinned.webp) |
| accounts-picker | [dark](dark/accounts-picker.webp) | [light](light/accounts-picker.webp) |
| accounts-picker-acp | [dark](dark/accounts-picker-acp.webp) | [light](light/accounts-picker-acp.webp) |
| accounts-picker-antigravity | [dark](dark/accounts-picker-antigravity.webp) | [light](light/accounts-picker-antigravity.webp) |
| accounts-picker-claude | [dark](dark/accounts-picker-claude.webp) | [light](light/accounts-picker-claude.webp) |
| accounts-picker-shell | [dark](dark/accounts-picker-shell.webp) | [light](light/accounts-picker-shell.webp) |
| dialog-new-tab-run-on | [dark](dark/dialog-new-tab-run-on.webp) | [light](light/dialog-new-tab-run-on.webp) |
| dialog-new-tab-run-on-machine | [dark](dark/dialog-new-tab-run-on-machine.webp) | [light](light/dialog-new-tab-run-on-machine.webp) |
| folder-trust-card | [dark](dark/folder-trust-card.webp) | [light](light/folder-trust-card.webp) |
| folder-trust-card-only | [dark](dark/folder-trust-card-only.webp) | [light](light/folder-trust-card-only.webp) |
| folder-trust-chat | [dark](dark/folder-trust-chat.webp) | [light](light/folder-trust-chat.webp) |
| machines-access-levels | [dark](dark/machines-access-levels.webp) | [light](light/machines-access-levels.webp) |
| machines-folders-edit | [dark](dark/machines-folders-edit.webp) | [light](light/machines-folders-edit.webp) |
| machines-folders-error | [dark](dark/machines-folders-error.webp) | [light](light/machines-folders-error.webp) |
| machines-full-access-ask | [dark](dark/machines-full-access-ask.webp) | [light](light/machines-full-access-ask.webp) |
| machines-list | [dark](dark/machines-list.webp) | [light](light/machines-list.webp) |
| machines-more | [dark](dark/machines-more.webp) | [light](light/machines-more.webp) |
| machines-pair-1-address | [dark](dark/machines-pair-1-address.webp) | [light](light/machines-pair-1-address.webp) |
| machines-pair-2-verify | [dark](dark/machines-pair-2-verify.webp) | [light](light/machines-pair-2-verify.webp) |
| machines-pair-3-access | [dark](dark/machines-pair-3-access.webp) | [light](light/machines-pair-3-access.webp) |
| machines-pair-4-folders | [dark](dark/machines-pair-4-folders.webp) | [light](light/machines-pair-4-folders.webp) |
| safety-paired-machines | [dark](dark/safety-paired-machines.webp) | [light](light/safety-paired-machines.webp) |
| settings-accounts | [dark](dark/settings-accounts.webp) | [light](light/settings-accounts.webp) |
| settings-accounts-extensions | [dark](dark/settings-accounts-extensions.webp) | [light](light/settings-accounts-extensions.webp) |
| settings-accounts-extensions-2 | [dark](dark/settings-accounts-extensions-2.webp) | [light](light/settings-accounts-extensions-2.webp) |
| settings-accounts-extensions-3 | [dark](dark/settings-accounts-extensions-3.webp) | [light](light/settings-accounts-extensions-3.webp) |
| settings-accounts-plugins | [dark](dark/settings-accounts-plugins.webp) | [light](light/settings-accounts-plugins.webp) |
| settings-accounts-providers | [dark](dark/settings-accounts-providers.webp) | [light](light/settings-accounts-providers.webp) |
| settings-accounts-providers-2 | [dark](dark/settings-accounts-providers-2.webp) | [light](light/settings-accounts-providers-2.webp) |
| settings-accounts-providers-3 | [dark](dark/settings-accounts-providers-3.webp) | [light](light/settings-accounts-providers-3.webp) |
| settings-accounts-providers-4 | [dark](dark/settings-accounts-providers-4.webp) | [light](light/settings-accounts-providers-4.webp) |
| settings-accounts-team | [dark](dark/settings-accounts-team.webp) | [light](light/settings-accounts-team.webp) |
| settings-accounts-team-2 | [dark](dark/settings-accounts-team-2.webp) | [light](light/settings-accounts-team-2.webp) |
| settings-accounts-team-3 | [dark](dark/settings-accounts-team-3.webp) | [light](light/settings-accounts-team-3.webp) |
| settings-accounts-team-4 | [dark](dark/settings-accounts-team-4.webp) | [light](light/settings-accounts-team-4.webp) |
| settings-accounts-usage | [dark](dark/settings-accounts-usage.webp) | [light](light/settings-accounts-usage.webp) |
| settings-accounts-usage-2 | [dark](dark/settings-accounts-usage-2.webp) | [light](light/settings-accounts-usage-2.webp) |
| settings-appearance | [dark](dark/settings-appearance.webp) | [light](light/settings-appearance.webp) |
| settings-appearance-appearance | [dark](dark/settings-appearance-appearance.webp) | [light](light/settings-appearance-appearance.webp) |
| settings-appearance-appearance-2 | [dark](dark/settings-appearance-appearance-2.webp) | [light](light/settings-appearance-appearance-2.webp) |
| settings-appearance-appearance-3 | [dark](dark/settings-appearance-appearance-3.webp) | [light](light/settings-appearance-appearance-3.webp) |
| settings-appearance-appearance-4 | [dark](dark/settings-appearance-appearance-4.webp) | [light](light/settings-appearance-appearance-4.webp) |
| settings-appearance-layout | [dark](dark/settings-appearance-layout.webp) | [light](light/settings-appearance-layout.webp) |
| settings-appearance-terminal | [dark](dark/settings-appearance-terminal.webp) | [light](light/settings-appearance-terminal.webp) |
| settings-appearance-terminal-2 | [dark](dark/settings-appearance-terminal-2.webp) | [light](light/settings-appearance-terminal-2.webp) |
| settings-general | [dark](dark/settings-general.webp) | [light](light/settings-general.webp) |
| settings-general-about | [dark](dark/settings-general-about.webp) | [light](light/settings-general-about.webp) |
| settings-general-about-2 | [dark](dark/settings-general-about-2.webp) | [light](light/settings-general-about-2.webp) |
| settings-general-alerts | [dark](dark/settings-general-alerts.webp) | [light](light/settings-general-alerts.webp) |
| settings-general-alerts-2 | [dark](dark/settings-general-alerts-2.webp) | [light](light/settings-general-alerts-2.webp) |
| settings-general-alerts-3 | [dark](dark/settings-general-alerts-3.webp) | [light](light/settings-general-alerts-3.webp) |
| settings-general-general | [dark](dark/settings-general-general.webp) | [light](light/settings-general-general.webp) |
| settings-general-general-2 | [dark](dark/settings-general-general-2.webp) | [light](light/settings-general-general-2.webp) |
| settings-general-general-3 | [dark](dark/settings-general-general-3.webp) | [light](light/settings-general-general-3.webp) |
| settings-general-general-4 | [dark](dark/settings-general-general-4.webp) | [light](light/settings-general-general-4.webp) |
| settings-general-git | [dark](dark/settings-general-git.webp) | [light](light/settings-general-git.webp) |
| settings-general-git-2 | [dark](dark/settings-general-git-2.webp) | [light](light/settings-general-git-2.webp) |
| settings-general-git-3 | [dark](dark/settings-general-git-3.webp) | [light](light/settings-general-git-3.webp) |
| settings-general-history | [dark](dark/settings-general-history.webp) | [light](light/settings-general-history.webp) |
| settings-general-history-2 | [dark](dark/settings-general-history-2.webp) | [light](light/settings-general-history-2.webp) |
| settings-general-inapp-browser | [dark](dark/settings-general-inapp-browser.webp) | [light](light/settings-general-inapp-browser.webp) |
| settings-general-inapp-browser-2 | [dark](dark/settings-general-inapp-browser-2.webp) | [light](light/settings-general-inapp-browser-2.webp) |
| settings-general-inapp-browser-3 | [dark](dark/settings-general-inapp-browser-3.webp) | [light](light/settings-general-inapp-browser-3.webp) |
| settings-general-keys | [dark](dark/settings-general-keys.webp) | [light](light/settings-general-keys.webp) |
| settings-general-keys-10 | [dark](dark/settings-general-keys-10.webp) | [light](light/settings-general-keys-10.webp) |
| settings-general-keys-11 | [dark](dark/settings-general-keys-11.webp) | [light](light/settings-general-keys-11.webp) |
| settings-general-keys-12 | [dark](dark/settings-general-keys-12.webp) | [light](light/settings-general-keys-12.webp) |
| settings-general-keys-13 | [dark](dark/settings-general-keys-13.webp) | [light](light/settings-general-keys-13.webp) |
| settings-general-keys-14 | [dark](dark/settings-general-keys-14.webp) | [light](light/settings-general-keys-14.webp) |
| settings-general-keys-2 | [dark](dark/settings-general-keys-2.webp) | [light](light/settings-general-keys-2.webp) |
| settings-general-keys-3 | [dark](dark/settings-general-keys-3.webp) | [light](light/settings-general-keys-3.webp) |
| settings-general-keys-4 | [dark](dark/settings-general-keys-4.webp) | [light](light/settings-general-keys-4.webp) |
| settings-general-keys-5 | [dark](dark/settings-general-keys-5.webp) | [light](light/settings-general-keys-5.webp) |
| settings-general-keys-6 | [dark](dark/settings-general-keys-6.webp) | [light](light/settings-general-keys-6.webp) |
| settings-general-keys-7 | [dark](dark/settings-general-keys-7.webp) | [light](light/settings-general-keys-7.webp) |
| settings-general-keys-8 | [dark](dark/settings-general-keys-8.webp) | [light](light/settings-general-keys-8.webp) |
| settings-general-keys-9 | [dark](dark/settings-general-keys-9.webp) | [light](light/settings-general-keys-9.webp) |
| settings-general-notes | [dark](dark/settings-general-notes.webp) | [light](light/settings-general-notes.webp) |
| settings-general-onboarding | [dark](dark/settings-general-onboarding.webp) | [light](light/settings-general-onboarding.webp) |
| settings-general-onboarding-2 | [dark](dark/settings-general-onboarding-2.webp) | [light](light/settings-general-onboarding-2.webp) |
| settings-general-onboarding-3 | [dark](dark/settings-general-onboarding-3.webp) | [light](light/settings-general-onboarding-3.webp) |
| settings-general-projects | [dark](dark/settings-general-projects.webp) | [light](light/settings-general-projects.webp) |
| settings-machines | [dark](dark/settings-machines.webp) | [light](light/settings-machines.webp) |
| settings-machines-browser | [dark](dark/settings-machines-browser.webp) | [light](light/settings-machines-browser.webp) |
| settings-machines-machines | [dark](dark/settings-machines-machines.webp) | [light](light/settings-machines-machines.webp) |
| settings-safety | [dark](dark/settings-safety.webp) | [light](light/settings-safety.webp) |
| settings-safety-assistants | [dark](dark/settings-safety-assistants.webp) | [light](light/settings-safety-assistants.webp) |
| settings-safety-assistants-2 | [dark](dark/settings-safety-assistants-2.webp) | [light](light/settings-safety-assistants-2.webp) |
| settings-safety-libraries | [dark](dark/settings-safety-libraries.webp) | [light](light/settings-safety-libraries.webp) |
| settings-safety-libraries-2 | [dark](dark/settings-safety-libraries-2.webp) | [light](light/settings-safety-libraries-2.webp) |
| settings-safety-permissions | [dark](dark/settings-safety-permissions.webp) | [light](light/settings-safety-permissions.webp) |

## Catalogue themes (10)

Dracula (dark) and iTerm2 Solarized Light, imported themes.

- [dracula-appearance](catalogue/dracula-appearance.webp)
- [dracula-menu](catalogue/dracula-menu.webp)
- [dracula-palette](catalogue/dracula-palette.webp)
- [dracula-tree-hover](catalogue/dracula-tree-hover.webp)
- [dracula-window](catalogue/dracula-window.webp)
- [iterm2-solarized-light-appearance](catalogue/iterm2-solarized-light-appearance.webp)
- [iterm2-solarized-light-menu](catalogue/iterm2-solarized-light-menu.webp)
- [iterm2-solarized-light-palette](catalogue/iterm2-solarized-light-palette.webp)
- [iterm2-solarized-light-tree-hover](catalogue/iterm2-solarized-light-tree-hover.webp)
- [iterm2-solarized-light-window](catalogue/iterm2-solarized-light-window.webp)

## Fixes

| Defect | Before | After |
|---|---|---|
| Bots view, Models fold: two chevrons on each select | [dark](fixes/bots-models-select-before-dark.png), [light](fixes/bots-models-select-before-light.png) | [dark](fixes/bots-models-select-after-dark.png), [light](fixes/bots-models-select-after-light.png) |
| Team view side: Hand to the leader wrapped onto three lines | [dark](fixes/team-hand-before-dark.png), [light](fixes/team-hand-before-light.png) | [dark](fixes/team-hand-after-dark.png), [light](fixes/team-hand-after-light.png) |
| New bot: the face hint at 3.3:1 (icon token on text) | [dark](fixes/newbot-hint-before-dark.png), [light](fixes/newbot-hint-before-light.png) | [dark](fixes/newbot-hint-after-dark.png), [light](fixes/newbot-hint-after-light.png) |
| New trigger: each field's note squeezed into the 72 px label column | [dark](fixes/triggers-note-before-dark.png), [light](fixes/triggers-note-before-light.png) | [dark](fixes/triggers-note-after-dark.png), [light](fixes/triggers-note-after-light.png) |
| History, empty: the hint at 3.3:1 to 3.6:1 (icon token on text) | [dark](fixes/history-hint-before-dark.png), [light](fixes/history-hint-before-light.png) | [dark](fixes/history-hint-after-dark.png), [light](fixes/history-hint-after-light.png) |
| New trigger: captions cut with an ellipsis in a 72 px column | [dark](fixes/triggers-captions-before-dark.png), [light](fixes/triggers-captions-before-light.png) | [dark](fixes/triggers-captions-after-dark.png), [light](fixes/triggers-captions-after-light.png) |
| Digest: "1 lines" for one line | [dark](fixes/digest-one-line-before-dark.png), [light](fixes/digest-one-line-before-light.png) | [dark](fixes/digest-one-line-after-dark.png), [light](fixes/digest-one-line-after-light.png) |
| Night tidy card in the sidebar: line text a few letters wide | [dark](fixes/night-tidy-narrow-before-dark.png), [light](fixes/night-tidy-narrow-before-light.png) | [dark](fixes/night-tidy-narrow-after-dark.png), [light](fixes/night-tidy-narrow-after-light.png) |
| History tab: the count, the day and the run length at 3.3:1 to 3.6:1 (icon token on text) | [dark](fixes/history-text-before-dark.png), [light](fixes/history-text-before-light.png) | [dark](fixes/history-text-after-dark.png), [light](fixes/history-text-after-light.png) |
| Knock popover: its time and key hint at 2.9:1 to 3.4:1 (icon token on text) | [dark](fixes/knock-text-before-dark.png), [light](fixes/knock-text-before-light.png) | [dark](fixes/knock-text-after-dark.png), [light](fixes/knock-text-after-light.png) |
| Board question's full text: pinned to the window's top-left corner | [dark](fixes/full-question-before-dark.png), [light](fixes/full-question-before-light.png) | [dark](fixes/full-question-after-dark.png), [light](fixes/full-question-after-light.png) |
| Bot Memory tab: Night tidy drawn as bare radios, no gaps | [dark](fixes/bots-memory-tidy-before-dark.png), [light](fixes/bots-memory-tidy-before-light.png) | [dark](fixes/bots-memory-tidy-after-dark.png), [light](fixes/bots-memory-tidy-after-light.png) |

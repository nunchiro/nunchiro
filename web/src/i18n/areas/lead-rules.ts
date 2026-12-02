// Lead structure stage 1 (mockup docs/design/lead-structure-m1 F1, F2): any session can coordinate its project, and the
// user's rules switchboard in Settings > Team > How this place works. English only until the translation pass.
declare module '../index' {
  interface AreaKeys {
    'lead.rules.merging': true;
    'lead.rules.checks': true;
    'lead.rules.running': true;
    'lead.rules.budget': true;
    'lead.rules.main': true;
    'lead.rules.mainNote': true;
    'lead.rules.judge': true;
    'lead.rules.judgeNote': true;
    'lead.rules.none': true;
    'lead.rules.paths': true;
    'lead.rules.pathsNote': true;
    'lead.rules.pathAdd': true;
    'lead.rules.pathField': true;
    'lead.rules.pathRemove': true;
    'lead.rules.unattended': true;
    'lead.rules.card': true;
    'lead.rules.act': true;
    'lead.rules.cardNote': true;
    'lead.rules.actNote': true;
    'lead.rules.small': true;
    'lead.rules.smallNote': true;
    'lead.rules.family': true;
    'lead.rules.familyNote': true;
    'lead.rules.turns': true;
    'lead.rules.runBudget': true;
    'lead.rules.runBudgetNote': true;
    'lead.rules.dayBudget': true;
    'lead.rules.dayBudgetNote': true;
    'lead.rules.heavy': true;
    'lead.rules.heavyNote': true;
    'lead.rules.heavyAuto': true;
    'lead.rules.heavyOne': true;
    'lead.rules.budgetCounts': true;
    'lead.rules.turnsNote': true;
    'lead.rules.contextAt': true;
    'lead.rules.contextAtNote': true;
    'lead.rules.always': true;
    'lead.rules.alwaysText': true;
    'lead.rules.alwaysOff': true;
    'lead.rules.writers': true;
    'lead.rules.atOnce': true;
    'lead.rules.seatsGone': true;
    'lead.rules.seatsGoneText': true;
    'lead.note.refused': true;
    'lead.rules.writersNote': true;
    'lead.rules.writersOn': true;
    'lead.rules.advanced': true;
    'lead.rules.safety': true;
    'lead.rules.outbox': true;
    'lead.rules.openFile': true;
    'lead.rules.custom': true;
    'lead.coord.from': true;
    'lead.coord.gone': true;
    'lead.rules.cardChanged': true;
    'lead.rules.cardReview': true;
    'lead.coord.fromAny': true;
    'lead.coord.cmd': true;
    'lead.coord.note': true;
    'lead.coord.moves': true;
    'lead.coord.already': true;
    'lead.coord.badge': true;
    'lead.coord.done': true;
    'lead.coord.openRules': true;
    'lead.coord.undo': true;
    'lead.coord.failed': true;
    'lead.coord.bot': true;
    'lead.coord.botNote': true;
    'lead.coord.offer': true;
    'lead.coord.offerNote': true;
    'lead.coord.notNow': true;
    'lead.coord.menu': true;
    'lead.rules.cardTitle': true;
    'lead.rules.cardLine': true;
    'lead.rules.cardUnreadable': true;
    'lead.rules.cardApply': true;
    'lead.rules.cardReadFirst': true;
    'lead.rules.cardKeep': true;
  }
}

export const en = {
  'lead.rules.merging': 'Merging',
  'lead.rules.checks': 'Checks',
  'lead.rules.running': 'Running',
  'lead.rules.budget': 'Budget',
  'lead.rules.main': 'Into main: ask me',
  'lead.rules.mainNote': 'Every merge into main waits for your card. Off: merges after the judge and required reviews pass.',
  'lead.rules.judge': 'Judge',
  'lead.rules.judgeNote': 'A goal run is done only when this passes. Agents cannot change it.',
  'lead.rules.none': 'None',
  'lead.rules.paths': 'Required review paths',
  'lead.rules.pathsNote': 'A Reviewer must pass changes here, whatever the way.',
  'lead.rules.pathAdd': 'Add path',
  'lead.rules.pathField': 'Path inside the project',
  'lead.rules.pathRemove': 'Remove {path}',
  'lead.rules.unattended': 'Before an unattended run',
  'lead.rules.card': 'Direction card',
  'lead.rules.act': 'Act, then report',
  'lead.rules.cardNote': 'The coordinator shows goal, done, judge and budget first.',
  'lead.rules.actNote': 'The coordinator starts at once and reports what it did.',
  'lead.rules.small': 'Small fixes',
  'lead.rules.smallNote': 'The coordinator makes small fixes itself, on its own branch.',
  'lead.rules.family': 'Reviewer from another model family',
  'lead.rules.familyNote': 'The Reviewer runs on Codex when Claude wrote the task, or on Claude when Codex did, where that agent is signed in and already trusted in the folder. Otherwise a fresh session of the agent that wrote it reviews.',
  'lead.rules.turns': 'Coordinator turn budget',
  'lead.rules.runBudget': 'Goal run budget',
  'lead.rules.runBudgetNote': 'The share of your week one goal run may use, for each account. A card comes at 80%; at 100% the run stops cleanly.',
  'lead.rules.dayBudget': 'Daily budget',
  'lead.rules.dayBudgetNote': 'Everything in this project in one day. A card comes at 80%.',
  'lead.rules.heavy': 'Heavy work on this Mac',
  'lead.rules.heavyNote': 'Compiles and test suites wait in line when the Mac is busy. One at a time: one such job of this project at a time.',
  'lead.rules.heavyAuto': 'Auto',
  'lead.rules.heavyOne': 'One at a time',
  'lead.rules.budgetCounts': 'A budget counts the weekly usage each account reports. An account that reports none is shown as unknown and never stops a run.',
  'lead.rules.turnsNote': 'Then a fresh session takes over with a checked handoff. Used from the next update.',
  'lead.rules.contextAt': 'Hand over at context',
  'lead.rules.contextAtNote': 'When the coordinator has used this much of its context, a fresh session takes over the same way, between turns. At most once in four hours.',
  'lead.rules.always': 'Always on.',
  'lead.rules.alwaysText': 'An agent cannot change these rules, its permissions or the judge, and cannot approve for you.',
  'lead.rules.alwaysOff': 'Cannot be turned off',
  'lead.rules.writers': 'Writers',
  'lead.rules.atOnce': 'Running at once',
  'lead.rules.seatsGone': '“Live seats” is gone.',
  'lead.rules.seatsGoneText': 'There is no number of seats to set. How much runs at once comes from one writer per task.',
  'lead.note.refused': 'Refused by Nunchiro. {name}',
  'lead.rules.writersNote': 'One per task. A second writing seat on the same task is refused. Scouts and reviewers are not limited; they are told to only read (Claude loses its edit tools; the rest is their instruction).',
  'lead.rules.writersOn': 'Enforced by Nunchiro',
  'lead.rules.advanced': 'Advanced',
  'lead.rules.safety': 'Safety limit: {n} live task seats in this project at once (seats on its tasks, and its leads). A stop against runaway loops, not a speed setting.',
  'lead.rules.outbox': 'Mail, posts and payments always wait on an Outbox card (Settings > Assistants).',
  'lead.rules.openFile': 'Open as file',
  'lead.rules.custom': 'Custom…',
  'lead.coord.from': 'Coordinate from a session',
  'lead.coord.gone': 'No session coordinates {project} now.',
  'lead.rules.cardReview': 'Review all changes',
  'lead.rules.cardChanged': 'The rules file changed after this card was shown. A new card shows it now.',
  'lead.coord.fromAny': 'Coordinate from…',
  'lead.coord.cmd': 'Coordinate from this session',
  'lead.coord.note': "It plans, starts sessions, staffs tasks and merges for {project}, under this project's rules.",
  'lead.coord.moves': '{name} stops coordinating. Its tasks stay.',
  'lead.coord.already': 'This session coordinates {project}.',
  'lead.coord.badge': 'Coordinator',
  'lead.coord.done': 'This session now coordinates {project}. Rules: How this place works.',
  'lead.coord.openRules': 'Open rules',
  'lead.coord.undo': '{name} coordinates {project}',
  'lead.coord.failed': 'The coordinator did not change. Try again.',
  'lead.coord.bot': 'Give it a bot…',
  'lead.coord.botNote': 'Optional: a face, a name and memory that carry over to new conversations.',
  'lead.coord.offer': 'Give it a bot?',
  'lead.coord.offerNote': 'A face, a name and memory that carry over when this coordinator hands over.',
  'lead.coord.notNow': 'Not now',
  'lead.coord.menu': 'Session actions',
  'lead.rules.cardTitle': 'Rules file changed',
  'lead.rules.cardLine': 'playbook.toml was edited outside Settings. Until you apply it, the old rules hold.',
  'lead.rules.cardUnreadable': 'playbook.toml was edited outside Settings and does not read as rules. The old rules hold.',
  'lead.rules.cardApply': 'Apply',
  'lead.rules.cardReadFirst': 'Read all the changes first',
  'lead.rules.cardKeep': 'Keep my rules',
};

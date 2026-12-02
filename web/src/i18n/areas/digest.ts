// Lead structure m5 F3 (mockup docs/design/lead-structure-m5/index.html, F3): the Digest page, Home's Digest row and
// Settings > General > What comes to you. English only until the translation pass.
declare module '../index' {
  interface AreaKeys {
    'digest.title': true;
    'digest.countedBy': true;
    'digest.sinceAt': true;
    'digest.sinceDay': true;
    'digest.since': true;
    'digest.sinceLeft': true;
    'digest.today': true;
    'digest.markRead': true;
    'digest.fig.merged': true;
    'digest.fig.reviews': true;
    'digest.fig.schedules': true;
    'digest.fig.wrong': true;
    'digest.cards': true;
    'digest.wrong': true;
    'digest.wrongNote': true;
    'digest.home': true;
    'digest.lines': true;
    'digest.lines.one': true;
    'digest.brief': true;
    'digest.suggestions': true;
    'digest.suggestionsNote': true;
    'digest.empty': true;
    'digest.foot': true;
    'digest.new': true;
    'digest.taskWrong': true;
    'digest.act.open': true;
    'digest.act.runAgain': true;
    'digest.act.tidy': true;
    'digest.act.yes': true;
    'digest.act.create': true;
    'digest.act.addRole': true;
    'digest.act.notNow': true;
    'digest.act.closeIt': true;
    'digest.act.stillOpen': true;
    'digest.act.keepOn': true;
    'digest.act.pause': true;
    'digest.cardLine': true;
    'digest.set.title': true;
    'digest.set.lede': true;
    'digest.set.cardsHead': true;
    'digest.set.rulesHead': true;
    'digest.set.digestHead': true;
    'digest.set.always': true;
    'digest.set.byRules': true;
    'digest.set.card': true;
    'digest.set.digest': true;
    'digest.set.outbox': true;
    'digest.set.outboxNote': true;
    'digest.set.outboxOn': true;
    'digest.set.permissions': true;
    'digest.set.permissionsNote': true;
    'digest.set.deletes': true;
    'digest.set.deletesNote': true;
    'digest.set.ruleChange': true;
    'digest.set.ruleChangeNote': true;
    'digest.set.spend': true;
    'digest.set.spendNote': true;
    'digest.set.goalEnd': true;
    'digest.set.goalEndNote': true;
    'digest.set.question': true;
    'digest.set.questionNote': true;
    'digest.set.main': true;
    'digest.set.mainNote': true;
    'digest.set.direction': true;
    'digest.set.directionNote': true;
    'digest.set.g.merged': true;
    'digest.set.g.mergedNote': true;
    'digest.set.g.reviews': true;
    'digest.set.g.reviewsNote': true;
    'digest.set.g.schedules': true;
    'digest.set.g.schedulesNote': true;
    'digest.set.g.notes': true;
    'digest.set.g.notesNote': true;
    'digest.set.g.stalls': true;
    'digest.set.g.stallsNote': true;
    'digest.set.g.suggestions': true;
    'digest.set.g.suggestionsNote': true;
    'digest.set.shows': true;
    'digest.set.showsNote': true;
    'digest.set.first': true;
    'digest.set.morning': true;
    'digest.set.off': true;
    'digest.set.fixed': true;
    'digest.set.fixedText': true;
    'digest.set.failed': true;
  }
}

export const en = {
  'digest.title': 'Digest',
  'digest.countedBy': 'counted by Nunchiro',
  'digest.sinceAt': 'since you left at {at}',
  'digest.sinceDay': 'today so far',
  'digest.since': 'Since',
  'digest.sinceLeft': 'Since you left',
  'digest.today': 'Today so far',
  'digest.markRead': 'Mark read',
  'digest.fig.merged': 'tasks merged by your rules',
  'digest.fig.reviews': 'reviews, {n} passed',
  'digest.fig.schedules': 'schedules ran',
  'digest.fig.wrong': 'went wrong',
  'digest.cards': '{n} cards wait for you',
  'digest.wrong': 'Went wrong',
  'digest.wrongNote': 'tried again once, then left for you to read',
  'digest.home': 'Home',
  'digest.lines': '{n} lines',
  'digest.lines.one': '{n} line',
  'digest.brief': "{name}'s brief",
  'digest.suggestions': 'Suggestions',
  'digest.suggestionsNote': 'nothing happens unless you press',
  'digest.empty': 'Nothing new since then. Merges, reviews, schedule runs and suggestions show here as your agents work.',
  'digest.foot': 'Nothing here needs a press.',
  'digest.new': '{n} new',
  'digest.taskWrong': 'went wrong',
  'digest.act.open': 'Open',
  'digest.act.runAgain': 'Run again',
  'digest.act.tidy': 'Tidy',
  'digest.act.yes': 'Yes',
  'digest.act.create': 'Create',
  'digest.act.addRole': 'Add the role',
  'digest.act.notNow': 'Not now',
  'digest.act.closeIt': 'Done, close it',
  'digest.act.stillOpen': 'Still open',
  'digest.act.keepOn': 'Keep it on',
  'digest.act.pause': 'Pause schedule',
  'digest.cardLine': 'From the digest',
  'digest.set.title': 'What comes to you',
  'digest.set.lede': 'A card waits for your answer. A digest line is read once and waits for nothing.',
  'digest.set.cardsHead': 'A card: it cannot be undone, goes outside, or changes what you allowed',
  'digest.set.rulesHead': 'A card while your rules say so',
  'digest.set.digestHead': 'In the digest',
  'digest.set.always': 'Always a card',
  'digest.set.byRules': 'Follows each project’s rules',
  'digest.set.card': 'Card',
  'digest.set.digest': 'Digest',
  'digest.set.outbox': 'Outbox',
  'digest.set.outboxNote': 'Mail, calendar invites, posts, payments.',
  'digest.set.outboxOn': 'On · Settings › Assistants',
  'digest.set.permissions': 'Permissions',
  'digest.set.permissionsNote': 'A command that asks, a new plugin or widget source, a setup script, another account.',
  'digest.set.deletes': 'Deleting for good',
  'digest.set.deletesNote': 'Closing someone else’s session.',
  'digest.set.ruleChange': 'A rule change an agent proposes',
  'digest.set.ruleChangeNote': 'playbook.toml edits, a new schedule or trigger.',
  'digest.set.spend': 'Spending',
  'digest.set.spendNote': 'A Codex reset ticket.',
  'digest.set.goalEnd': 'A goal run that ends with no judge',
  'digest.set.goalEndNote': 'You are the judge.',
  'digest.set.question': 'A question only you can answer',
  'digest.set.questionNote': 'Taste and direction. One at a time.',
  'digest.set.main': 'Merging',
  'digest.set.mainNote': 'Follows “Into main: ask me” and “Task work: ask me” in each project.',
  'digest.set.direction': 'Before an unattended run',
  'digest.set.directionNote': 'The direction card. Follows each project’s rule.',
  'digest.set.g.merged': 'Task merged by your rules',
  'digest.set.g.mergedNote': 'A merge your rules allowed with no card.',
  'digest.set.g.reviews': 'Reviews',
  'digest.set.g.reviewsNote': 'Passed, or sent back for changes.',
  'digest.set.g.schedules': 'Schedules',
  'digest.set.g.schedulesNote': 'Runs. A failed run is tried again once, then goes under Went wrong.',
  'digest.set.g.notes': 'Notes and memory',
  'digest.set.g.notesNote': 'A memory file to tidy, open loops.',
  'digest.set.g.stalls': 'Stalls',
  'digest.set.g.stallsNote': 'One nudge first. Then a red state on the task and a line under Went wrong.',
  'digest.set.g.suggestions': 'Suggestions',
  'digest.set.g.suggestionsNote': 'A bot offers a bot, a lead offers a role. Nothing happens unless you press.',
  'digest.set.shows': 'Shows',
  'digest.set.showsNote': 'Opens by itself once a day. It never uses the needs-you colour.',
  'digest.set.first': 'First open of the day',
  'digest.set.morning': 'At 08:00',
  'digest.set.off': 'Off',
  'digest.set.fixed': 'Always on.',
  'digest.set.fixedText': 'An agent cannot move a kind from Card to Digest, and cannot answer a card for you.',
  'digest.set.failed': 'That did not change. Try again.',
};

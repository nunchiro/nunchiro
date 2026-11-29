// Lead structure stage 2 (mockup docs/design/lead-structure-m1 F3): the goal run's chip and Direction card. English
// only until the translation pass.
declare module '../index' {
  interface AreaKeys {
    'goal.card.redrafted': true;
    'goal.card.endedNoJudge': true;
    'goal.card.endedJudged': true;
    'goal.card.late': true;
    'goal.card.tomorrow': true;
    'goal.card.whyStopped': true;
    'goal.card.stoppedAt': true;
    'goal.line.stopped': true;
    'goal.chip.ask': true;
    'goal.chip.judge': true;
    'goal.chip.just': true;
    'goal.line.card': true;
    'goal.line.report': true;
    'goal.card.title': true;
    'goal.card.waits': true;
    'goal.card.started': true;
    'goal.card.goal': true;
    'goal.card.done': true;
    'goal.card.judge': true;
    'goal.card.judgeRules': true;
    'goal.card.judgeSet': true;
    'goal.card.budget': true;
    'goal.card.seats': true;
    'goal.card.turns': true;
    'goal.card.stop': true;
    'goal.card.stopAt': true;
    'goal.card.asks': true;
    'goal.card.asksMain': true;
    'goal.card.asksWork': true;
    'goal.card.asksOutward': true;
    'goal.card.why': true;
    'goal.card.whyAct': true;
    'goal.card.edit': true;
    'goal.card.start': true;
    'goal.card.unreviewedTitle': true;
    'goal.card.unreviewed': true;
    'goal.card.unreviewedMore': true;
    'goal.card.moved': true;
    'goal.card.unread': true;
    'goal.card.noPoint': true;
    'goal.end.title': true;
    'goal.end.line': true;
    'goal.end.yes': true;
    'goal.end.onCard': true;
    'budget.card.run': true;
    'budget.card.day': true;
    'budget.card.used': true;
    'budget.card.noAnswerRun': true;
    'budget.card.noAnswerDay': true;
    'budget.card.addRun': true;
    'budget.card.addDay': true;
    'budget.card.stop': true;
    'budget.card.onCard': true;
    'budget.card.over': true;
    'budget.card.gone': true;
    'goal.card.whyBudget': true;
  }
}

export const en = {
  'goal.card.redrafted': 'The coordinator changed the direction. Review it again, then Start.',
  'goal.card.endedNoJudge': "Ended without a judge",
  'goal.card.endedJudged': "Ended: the judge passed on {commit}",
  'goal.card.late': "The stop time {at} has passed since the draft: edit it, then Start.",
  'goal.card.tomorrow': "{at} tomorrow",
  'goal.card.whyStopped': "Posted because the stop time came before the judge passed.",
  'goal.card.stoppedAt': "Stopped at {at}: no new seats; open tasks are finished or parked",
  'goal.line.stopped': "Goal run stopped at {at} \u00b7 the coordinator wraps up and reports",
  'goal.chip.ask': "This looks like a goal run: set a judge?",
  'goal.chip.judge': "Set a judge",
  'goal.chip.just': "Just do it",
  'goal.line.card': "Goal run · judge from this project's rules",
  'goal.line.report': "Goal run started · reported, as this project's rules say",
  'goal.card.title': "Direction",
  'goal.card.waits': "drafted by this coordinator · nothing runs until you press Start",
  'goal.card.started': "the run started: act, then report",
  'goal.card.goal': "Goal",
  'goal.card.done': "Done means",
  'goal.card.judge': "Judge",
  'goal.card.judgeRules': "from this project's rules",
  'goal.card.judgeSet': "set for this run",
  'goal.card.budget': "Budget",
  'goal.card.seats': "{n} seats",
  'goal.card.turns': "{n} coordinator turns",
  'goal.card.stop': "stop at {at}",
  'goal.card.stopAt': "Stop at",
  'goal.card.asks': "Asks you",
  'goal.card.asksMain': "Merging into main",
  'goal.card.asksWork': "merging task work",
  'goal.card.asksOutward': "anything outward",
  'goal.card.why': "Shown because \"Before an unattended run\" is Direction card.",
  'goal.card.whyAct': "Posted because \"Before an unattended run\" is Act, then report.",
  'goal.card.edit': "Edit",
  'goal.card.start': "Start",
  'goal.card.unreviewedTitle': "Not reviewed",
  'goal.card.unreviewed': "Commits since you last looked that were not reviewed: {n}. Start accepts them.",
  'goal.card.unreviewedMore': "and {n} more",
  'goal.card.moved': "The checkout moved since this card. Ask the coordinator to draft it again.",
  'goal.card.unread': "The checkout could not be read when this card was drafted. Ask the coordinator to draft it again.",
  'goal.card.noPoint': "Start accepts the checkout as it is now; there is no earlier point to list from.",
  'goal.end.title': "End the goal run?",
  'goal.end.line': "The coordinator says the run is done. No judge is set for it, so it ends only on your word.",
  'goal.end.yes': "End the run",
  'goal.end.onCard': "End the run on its card in Decisions.",
  'budget.card.run': "Run budget nearly used",
  'budget.card.day': "Daily budget nearly used",
  'budget.card.used': "{used} of {limit}% of the week used",
  'budget.card.noAnswerRun': "No answer: the run stops at {limit}%. Seats finish their turn and the handoff note is written. Nothing is lost.",
  'budget.card.noAnswerDay': "No answer: a goal run stops at {limit}% today. Seats finish their turn and the handoff note is written.",
  'budget.card.addRun': "Add 10% for this run",
  'budget.card.addDay': "Add 10% for today",
  'budget.card.stop': "Stop at the limit",
  'budget.card.onCard': "Answer it on its card in Decisions.",
  'budget.card.over': "This budget card is for a run or a day that is over.",
  'budget.card.gone': "This project used its daily budget today. Answer its card in Decisions or raise the daily budget, then Start.",
  'goal.card.whyBudget': "Posted because the run used its budget.",
};

// Coordinator turnover (team/turnover.rs; lead/Turnover.tsx): the quiet line when a fresh session took over, the line
// while the old one writes its note, the failed handoff check's card, and the ⋯ menu's Hand over now. English only for
// now (the other languages fall back to it until their native read).
declare module '../index' {
  interface AreaKeys {
    'turnover.took': true;
    'turnover.tookAnyway': true;
    'turnover.asking': true;
    'turnover.held': true;
    'turnover.showNote': true;
    'turnover.hideNote': true;
    'turnover.noNote': true;
    'turnover.failed': true;
    'turnover.failedMeta': true;
    'turnover.notes': true;
    'turnover.notesNot': true;
    'turnover.notesAgo': true;
    'turnover.notesNow': true;
    'turnover.tasksOne': true;
    'turnover.tasksOther': true;
    'turnover.tasksOk': true;
    'turnover.waits': true;
    'turnover.finish': true;
    'turnover.anyway': true;
    'turnover.handNow': true;
    'turnover.past': true;
    'turnover.keepIt': true;
    'turnover.startFailed': true;
    'turnover.startFailedNote': true;
    'turnover.keepSession': true;
    'turnover.retry': true;
    'turnover.handNote': true;
    'turnover.err.ended': true;
    'turnover.err.noSession': true;
    'turnover.err.stopped': true;
    'turnover.err.notStarted': true;
  }
}

export const en = {
  'turnover.took': 'Turn {n}: a fresh session took over · handoff checked: notes, task list',
  'turnover.tookAnyway': 'Turn {n}: a fresh session took over · started anyway, past the handoff check',
  'turnover.asking': 'Turn {n}: writing the handoff note before a fresh session takes over',
  'turnover.held': 'Turn {n}: handoff checked · Waiting: memory pressure',
  'turnover.showNote': 'Show note',
  'turnover.hideNote': 'Hide note',
  'turnover.noNote': 'No handoff note was written.',
  'turnover.failed': 'Handoff check failed',
  'turnover.failedMeta': 'turn budget reached at {n} · {time}',
  'turnover.notes': 'Notes written',
  'turnover.notesNot': 'Notes not written since the handover was asked',
  'turnover.notesAgo': 'handoff.md · {n} min ago',
  'turnover.notesNow': 'handoff.md · just now',
  'turnover.tasksOne': 'Task list: 1 open task is not in the notes',
  'turnover.tasksOther': 'Task list: {n} open tasks are not in the notes',
  'turnover.tasksOk': 'Task list: every open task is in the notes',
  'turnover.waits': 'The old session is still open and waits. Nothing new starts until you pick.',
  'turnover.finish': 'Ask it to finish the note',
  'turnover.anyway': 'Start anyway',
  'turnover.handNow': 'Hand over now',
  'turnover.past': "{name} is past its turn budget ({n}): it hands over at its next pause",
  'turnover.keepIt': "Keep it",
  'turnover.startFailed': "Handoff checked, but the fresh session could not start: {reason}",
  'turnover.startFailedNote': "This session keeps coordinating. Nothing is asked again until you pick.",
  'turnover.keepSession': "Keep this session",
  'turnover.retry': "Retry",
  'turnover.handNote': 'It writes its handoff note; a fresh session takes over once the note passes the check.',
  'turnover.err.ended': "{name}'s old session ended before the handoff finished, so no fresh session started.",
  'turnover.err.noSession': '{name} has no open session to hand over.',
  'turnover.err.stopped': 'The handover stopped: the old session ended or the core stopped while memory pressure held the fresh session.',
  'turnover.err.notStarted': 'The fresh session did not start, so the old session keeps coordinating.',
};

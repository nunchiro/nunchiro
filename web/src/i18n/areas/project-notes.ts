// Project notes (crates/nunchiro-core/src/project_notes.rs; approved lead-structure mockup, frame F5): the tab, the tree
// row, the start line's Undo, design first and its cards. English only for now (the other languages fall back to it
// until their native read).
declare module '../index' {
  interface AreaKeys {
    'pnotes.title': true;
    'pnotes.openFolder': true;
    'pnotes.none': true;
    'pnotes.decisions': true;
    'pnotes.decisionsNote': true;
    'pnotes.decisionsEmpty': true;
    'pnotes.roadmap': true;
    'pnotes.roadmapNote': true;
    'pnotes.roadmapEmpty': true;
    'pnotes.notStarted': true;
    'pnotes.progress': true;
    'pnotes.progressNote': true;
    'pnotes.progressEmpty': true;
    'pnotes.row': true;
    'pnotes.updated': true;
    'pnotes.started': true;
    'pnotes.designLine': true;
    'pnotes.approve': true;
    'pnotes.justDoIt': true;
    'pnotes.tellMore': true;
    'pnotes.roadmapCard': true;
    'pnotes.roadmapCardLine': true;
    'pnotes.roadmapWrite': true;
    'pnotes.err.link': true;
    'pnotes.err.notDesigning': true;
    'pnotes.err.changed': true;
    'pnotes.err.unreadable': true;
    'pnotes.err.tooBig': true;
    'pnotes.err.written': true;
    'pnotes.err.record': true;
    'pnotes.fileEdit': true;
    'pnotes.changed': true;
    'pnotes.turnOn': true;
    'pnotes.removed': true;
    'pnotes.userWords': true;
    'pnotes.err.roadmapChanged': true;
  }
}

export const en = {
  'pnotes.title': "Project notes",
  'pnotes.openFolder': "Open folder",
  'pnotes.none': "This project has no notes yet. They start at its first handover.",
  'pnotes.decisions': "Decisions",
  'pnotes.decisionsNote': "written when you decide",
  'pnotes.decisionsEmpty': "No decisions yet. A line is written here each time you decide something for this project.",
  'pnotes.roadmap': "Roadmap",
  'pnotes.roadmapNote': "milestones and their judge",
  'pnotes.roadmapEmpty': "No milestones yet. The coordinator proposes them, and nothing is written before your yes.",
  'pnotes.notStarted': "not started",
  'pnotes.progress': "Progress log",
  'pnotes.progressNote': "one line per handover and judge pass",
  'pnotes.progressEmpty': "Nothing logged yet. A line is added at each handover and each judge pass.",
  'pnotes.row': "Project notes",
  'pnotes.updated': "updated {time}",
  'pnotes.started': "Project notes started: decisions, roadmap, progress",
  'pnotes.designLine': "Design first \u00b7 no session starts until you approve the direction",
  'pnotes.approve': "Approve direction",
  'pnotes.justDoIt': "Just do it",
  'pnotes.tellMore': "Tell me more",
  'pnotes.roadmapCard': "{project}'s roadmap",
  'pnotes.roadmapCardLine': "The coordinator proposes these milestones for {path}. Nothing is written before your yes.",
  'pnotes.roadmapWrite': "Write it",
  'pnotes.err.link': "The project's .nunchiro/notes folder or one of its files is a link, so Nunchiro left it alone.",
  'pnotes.err.notDesigning': "This project is not designing first any more.",
  'pnotes.err.changed': "{file} changed since Nunchiro wrote it, so the project notes were kept. Delete .nunchiro/notes by hand if you want them gone.",
  'pnotes.err.unreadable': "Nunchiro cannot read {file}, so it left the project notes alone.",
  'pnotes.err.tooBig': "{file} is too large for Nunchiro to add to, so it left it alone.",
  'pnotes.err.written': "The project notes were written to since they started, so Undo no longer deletes them. Delete .nunchiro/notes by hand if you want them gone.",
  'pnotes.err.record': "Nunchiro cannot read its own record of the project notes, so it changed nothing.",
  'pnotes.fileEdit': "edited in the file",
  'pnotes.changed': "changed in the file",
  'pnotes.removed': "removed from the file",
  'pnotes.userWords': "\u2014 your words: \u201c{quote}\u201d",
  'pnotes.err.roadmapChanged': "{file} changed since Nunchiro wrote it, so the approved roadmap was not written over it. Edit the file yourself, or ask the coordinator to propose it again.",
  'pnotes.turnOn': "Project notes are off for this place \u00b7 Turn on",
};

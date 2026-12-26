// The skills of a role: Settings > Extensions > Skills > Roles (features/RoleSkills.tsx), and the core's refusals there.
declare module '../index' {
  interface AreaKeys {
    'roleSkills.view': true;
    'roleSkills.all': true;
    'roleSkills.roles': true;
    'roleSkills.lead': true;
    'roleSkills.does.Builder': true;
    'roleSkills.does.Reviewer': true;
    'roleSkills.does.Scout': true;
    'roleSkills.none': true;
    'roleSkills.count.one': true;
    'roleSkills.count.other': true;
    'roleSkills.n.source_changed': true;
    'roleSkills.n.gone': true;
    'roleSkills.n.broken': true;
    'roleSkills.always': true;
    'roleSkills.always.say': true;
    'roleSkills.always.item': true;
    'roleSkills.needed': true;
    'roleSkills.needed.say': true;
    'roleSkills.needed.item': true;
    'roleSkills.of': true;
    'roleSkills.always.full': true;
    'roleSkills.needed.full': true;
    'roleSkills.empty': true;
    'roleSkills.when': true;
    'roleSkills.whenIs': true;
    'roleSkills.remove': true;
    'roleSkills.add': true;
    'roleSkills.done': true;
    'roleSkills.search': true;
    'roleSkills.addOne': true;
    'roleSkills.addName': true;
    'roleSkills.not': true;
    'roleSkills.nothing': true;
    'roleSkills.source_changed': true;
    'roleSkills.source_changed.more': true;
    'roleSkills.source_changed.do': true;
    'roleSkills.gone': true;
    'roleSkills.gone.more': true;
    'roleSkills.broken': true;
    'roleSkills.broken.more': true;
    'roleSkills.broken.do': true;
    'roleSkills.broken.gone': true;
    'roleSkills.size': true;
    'roleSkills.sizeOf': true;
    'roleSkills.advice': true;
    'roleSkills.loading': true;
    'roleSkills.readOnly': true;
    'roleSkills.readOnly.more': true;
    'roleSkills.err.older': true;
    'roleSkills.err.older.more': true;
    'roleSkills.failed': true;
    'roleSkills.failed.more': true;
    'roleSkills.again': true;
    'roleSkills.err.long': true;
    'roleSkills.err.long.more': true;
    'roleSkills.err.other': true;
    'roleSkills.err.other.more': true;
    'roleSkills.err.changed': true;
    'roleSkills.err.changed.more': true;
    'roleSkills.err.copy': true;
    'roleSkills.err.copy.more': true;
    'roleSkills.err.missing': true;
    'roleSkills.err.save': true;
    'roleSkills.err.folder': true;
    'roleSkills.no.outside': true;
    'roleSkills.no.project': true;
    'roleSkills.no.own': true;
    'roleSkills.no.large': true;
    'roleSkills.no.large.more': true;
    'roleSkills.no.secret': true;
    'roleSkills.no.read': true;
  }
}
export const en = {
  'roleSkills.view': 'View',
  'roleSkills.all': 'All skills',
  'roleSkills.roles': 'Roles',
  'roleSkills.lead': 'Nunchiro gives these skills to each new worker in the role. The worker can still use the skills installed in its agent. A skill never changes what a worker may do. Workers on another Mac do not get them.',
  'roleSkills.does.Builder': 'Makes the change',
  'roleSkills.does.Reviewer': 'Checks the change',
  'roleSkills.does.Scout': 'Reads and reports',
  'roleSkills.none': 'No skills',
  'roleSkills.count.one': '{n} skill',
  'roleSkills.count.other': '{n} skills',
  'roleSkills.n.source_changed': '{n} changed',
  'roleSkills.n.gone': '{n} without original',
  'roleSkills.n.broken': '{n} cannot be read',
  'roleSkills.always': 'Always',
  'roleSkills.always.say': 'The full text is there from the start.',
  'roleSkills.always.item': 'The full text is there from the start',
  'roleSkills.needed': 'When needed',
  'roleSkills.needed.say': 'Name and one line at the start. Read when needed.',
  'roleSkills.needed.item': 'Name and one line. Read when needed',
  'roleSkills.of': '{n} of {max}',
  'roleSkills.always.full': 'Always is full ({n} of {n})',
  'roleSkills.needed.full': 'When needed is full ({n} of {n})',
  'roleSkills.empty': 'No skills yet. Workers in this role work without one.',
  'roleSkills.when': 'When {role} gets {skill}',
  'roleSkills.whenIs': 'When {role} gets {skill}: {how}',
  'roleSkills.remove': 'Remove from {role}',
  'roleSkills.add': 'Add a skill',
  'roleSkills.done': 'Done',
  'roleSkills.search': 'Search your skills',
  'roleSkills.addOne': 'Add',
  'roleSkills.addName': 'Add {skill}',
  'roleSkills.not': 'Not for roles',
  'roleSkills.nothing': 'No skill found for “{words}”. The list shows the skills in your own skill folders.',
  'roleSkills.source_changed': 'The original changed since you chose it.',
  'roleSkills.source_changed.more': 'New workers still get the text you chose.',
  'roleSkills.source_changed.do': 'Use the new text',
  'roleSkills.gone': 'The original is gone.',
  'roleSkills.gone.more': 'New workers still get the text you chose. You cannot choose it again after you remove it.',
  'roleSkills.broken': 'The saved copy cannot be read.',
  'roleSkills.broken.more': 'New workers in this role get no task until you choose the skill again or remove it.',
  'roleSkills.broken.do': 'Choose again',
  'roleSkills.broken.gone': 'New workers in this role get no task until you remove it.',
  'roleSkills.size': 'Text at each start',
  'roleSkills.sizeOf': '{size} of {limit} KB',
  'roleSkills.advice': 'At most three skills in total are advised for each role. With more, the gain gets smaller.',
  'roleSkills.loading': 'Reading the roles…',
  'roleSkills.readOnly': 'Read only.',
  'roleSkills.readOnly.more': 'You can change the skills of a role only on the Mac itself. Open Nunchiro on {mac} to change them.',
  'roleSkills.err.older': '{machine} runs an older Nunchiro that does not support remote settings.',
  'roleSkills.err.older.more': 'Update Nunchiro there.',
  'roleSkills.failed': 'The roles cannot be read.',
  'roleSkills.failed.more': 'Nothing was changed.',
  'roleSkills.again': 'Try again',
  'roleSkills.err.long': 'Not saved: the text would be too long.',
  'roleSkills.err.long.more': 'The full texts together would pass the limit of 24 KB. {skill} stays as it was. Use When needed for one of them.',
  'roleSkills.err.other': 'Not saved: the skills of this role changed in another window.',
  'roleSkills.err.other.more': 'You see the new list now. Choose again.',
  'roleSkills.err.changed': 'Not saved: {skill} changed after you opened the list.',
  'roleSkills.err.changed.more': 'Choose it again.',
  'roleSkills.err.copy': 'Not saved: the saved copy of {skill} cannot be read.',
  'roleSkills.err.copy.more': 'Choose it again or remove it first.',
  'roleSkills.err.missing': 'Not saved: {skill} is no longer in your own skill folders.',
  'roleSkills.err.folder': 'A folder of your own skills cannot be read.',
  'roleSkills.err.save': 'Not saved: the text of {skill} could not be written.',
  'roleSkills.no.outside': 'Added from outside.',
  'roleSkills.no.project': 'Lies inside the project {project}.',
  'roleSkills.no.own': 'A role takes only your own skills.',
  'roleSkills.no.large': 'Too large.',
  'roleSkills.no.large.more': 'A role takes a skill of at most 64 files and 1 MB.',
  'roleSkills.no.secret': 'Holds text that looks like a secret.',
  'roleSkills.no.read': 'Cannot be read as a skill.',
};

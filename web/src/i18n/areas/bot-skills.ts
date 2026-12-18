// Per-bot local skills UI strings (web/src/bots/BotSkills.tsx). English-first per repo policy.
declare module '../index' {
  interface AreaKeys {
    'bots.skills.title': true;
    'bots.skills.count': true;
    'bots.skills.add': true;
    'bots.skills.empty': true;
    'bots.skills.loading': true;
    'bots.skills.movedBadge': true;
    'bots.skills.restore': true;
    'bots.skills.removeAndRestore': true;
    'bots.skills.remove': true;
    'bots.skills.restoreAria': true;
    'bots.skills.removeRestoreAria': true;
    'bots.skills.removeAria': true;
    'bots.skills.restored': true;
    'bots.skills.disabledTitle': true;
    'bots.skills.disabledHint': true;
    'bots.skills.pickerTitle': true;
    'bots.skills.refresh': true;
    'bots.skills.close': true;
    'bots.skills.modeForSkill': true;
    'bots.skills.modeMove': true;
    'bots.skills.modeCopy': true;
    'bots.skills.multiFileOne': true;
    'bots.skills.multiFileMany': true;
    'bots.skills.scanning': true;
    'bots.skills.noneFound': true;
    'bots.skills.attached': true;
    'bots.skills.symlink': true;
    'bots.skills.confirmMove': true;
    'bots.skills.confirmCopy': true;
    'bots.skills.confirmMoveAria': true;
    'bots.skills.confirmCopyAria': true;
    'bots.skills.capReached': true;
    'bots.skills.source.agents': true;
    'bots.skills.source.claude': true;
    'bots.skills.source.codex': true;
    'bots.skills.source.nunchiro': true;
    'bots.skills.err.multiFileMove': true;
    'bots.skills.err.destExists': true;
    'bots.skills.err.maxSkills': true;
    'bots.skills.err.backupExists': true;
    'bots.skills.err.backupMissing': true;
    'bots.skills.err.botNotFound': true;
    'bots.skills.err.invalidName': true;
    'bots.skills.err.localNotFound': true;
    'bots.skills.err.notAttached': true;
  }
}

export const en = {
  'bots.skills.title': 'Skills',
  'bots.skills.count': '{n} of {max}',
  'bots.skills.add': 'Add local skill',
  'bots.skills.empty': 'No bot-specific skills attached yet. Move or copy local skills here to keep global chats lean.',
  'bots.skills.loading': 'Loading skills…',
  'bots.skills.movedBadge': 'Moved from global',
  'bots.skills.restore': 'Restore to global',
  'bots.skills.removeAndRestore': 'Remove & restore',
  'bots.skills.remove': 'Remove',
  'bots.skills.restoreAria': 'Restore {name} to global skills',
  'bots.skills.removeRestoreAria': 'Remove {name} from this bot and restore to global skills',
  'bots.skills.removeAria': 'Remove {name} from this bot',
  'bots.skills.restored': 'Restored {name} to {path}.',
  'bots.skills.disabledTitle': 'Disabled in global (backups)',
  'bots.skills.disabledHint': 'Moved out of global skills and still restorable with one click.',
  'bots.skills.pickerTitle': 'Local skills',
  'bots.skills.refresh': 'Refresh',
  'bots.skills.close': 'Done',
  'bots.skills.modeForSkill': 'Attach mode for {name}',
  'bots.skills.modeMove': 'Move to this bot only',
  'bots.skills.modeCopy': 'Copy only',
  'bots.skills.multiFileOne': 'Has 1 extra file — Copy SKILL.md only; Move disabled to keep supporting files intact',
  'bots.skills.multiFileMany': 'Has {n} extra files — Copy SKILL.md only; Move disabled to keep supporting files intact',
  'bots.skills.scanning': 'Scanning local skills…',
  'bots.skills.noneFound': 'No local skills found in ~/.claude/skills, ~/.agents/skills, ~/.codex/skills, or Nunchiro skills.',
  'bots.skills.attached': 'Attached',
  'bots.skills.symlink': 'symlink',
  'bots.skills.confirmMove': 'Move here',
  'bots.skills.confirmCopy': 'Copy here',
  'bots.skills.confirmMoveAria': 'Move {name} to this bot only',
  'bots.skills.confirmCopyAria': 'Copy {name} to this bot',
  'bots.skills.capReached': 'This bot already has the maximum of {max} skills.',
  'bots.skills.source.agents': 'Agents',
  'bots.skills.source.claude': 'Claude',
  'bots.skills.source.codex': 'Codex',
  'bots.skills.source.nunchiro': 'Nunchiro',
  'bots.skills.err.multiFileMove': 'This skill has supporting files beyond SKILL.md, so it cannot be moved out of global skills. Use Copy only instead.',
  'bots.skills.err.destExists': 'A skill with this name already exists in the global skills folder, so nothing was overwritten. Move or remove the existing global folder first, then try restoring again.',
  'bots.skills.err.maxSkills': 'This bot already has the maximum of {max} skills. Remove one before adding another.',
  'bots.skills.err.backupExists': 'A global skill backup already exists for this skill. Restore or remove the existing backup before moving it again.',
  'bots.skills.err.backupMissing': 'No global backup was found for this skill. Refresh the list and try again.',
  'bots.skills.err.botNotFound': 'That bot is no longer in your team. Refresh the list.',
  'bots.skills.err.invalidName': 'That skill name is not valid. Rename the skill folder using letters, digits, hyphens, or underscores.',
  'bots.skills.err.localNotFound': 'That local skill folder is no longer on disk. Refresh the list and try again.',
  'bots.skills.err.notAttached': 'That skill is no longer attached to this bot. Refresh the list.',
};

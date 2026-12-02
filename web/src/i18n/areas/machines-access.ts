// Phase 3 PR 3: each machine's access level (T3 Code's words), the 4-step pair flow, project folders, New tab's Run on and
// Safety & Trust's Paired machines. English only until the one translation pass (ticket 1035).
declare module '../index' {
  interface AreaKeys {
    'machinesAccess.pair': true;
    'machinesAccess.thisMac': true;
    'machinesAccess.thisMacLine': true;
    'machinesAccess.thisMacOpen': true;
    'machinesAccess.level.approval-required': true;
    'machinesAccess.level.auto-accept-edits': true;
    'machinesAccess.level.auto': true;
    'machinesAccess.level.full-access': true;
    'machinesAccess.levelDesc.approval-required': true;
    'machinesAccess.levelDesc.auto-accept-edits': true;
    'machinesAccess.levelDesc.auto': true;
    'machinesAccess.levelDesc.full-access': true;
    'machinesAccess.access': true;
    'machinesAccess.accessOf': true;
    'machinesAccess.fullAsk': true;
    'machinesAccess.fullYes': true;
    'machinesAccess.folders': true;
    'machinesAccess.foldersCount': true;
    'machinesAccess.foldersNone': true;
    'machinesAccess.editFolders': true;
    'machinesAccess.folderLocal': true;
    'machinesAccess.folderFor': true;
    'machinesAccess.folderAdd': true;
    'machinesAccess.folderRemove': true;
    'machinesAccess.foldersSave': true;
    'machinesAccess.foldersBad': true;
    'machinesAccess.noProjects': true;
    'machinesAccess.more': true;
    'machinesAccess.editAddress': true;
    'machinesAccess.newHere': true;
    'machinesAccess.typeFolder': true;
    'machinesAccess.startFolder': true;
    'machinesAccess.setFailed': true;
    'machinesAccess.retry': true;
    'machinesAccess.steps': true;
    'machinesAccess.step': true;
    'machinesAccess.step.address': true;
    'machinesAccess.step.verify': true;
    'machinesAccess.step.access': true;
    'machinesAccess.step.folders': true;
    'machinesAccess.back': true;
    'machinesAccess.continue': true;
    'machinesAccess.pairGo': true;
    'machinesAccess.verifyNote': true;
    'machinesAccess.rule': true;
    'machinesAccess.accessNote': true;
    'machinesAccess.recommended': true;
    'machinesAccess.runOn': true;
    'machinesAccess.option': true;
    'machinesAccess.optionDown': true;
    'machinesAccess.section': true;
    'machinesAccess.open': true;
    'machinesAccess.none': true;
    'machinesAccess.err.older': true;
    'machinesAccess.err.capped': true;
    'machinesAccess.err.home': true;
    'machinesAccess.err.folders': true;
  }
}

export const en = {
  'machinesAccess.pair': 'Pair a machine',
  'machinesAccess.thisMac': 'This Mac',
  'machinesAccess.thisMacLine': 'Local · permission per agent in Accounts & Models',
  'machinesAccess.thisMacOpen': 'Accounts & Models',
  'machinesAccess.level.approval-required': 'Approval required',
  'machinesAccess.level.auto-accept-edits': 'Auto-accept edits',
  'machinesAccess.level.auto': 'Auto',
  'machinesAccess.level.full-access': 'Full access',
  'machinesAccess.levelDesc.approval-required': 'Asks before edits and commands.',
  'machinesAccess.levelDesc.auto-accept-edits': 'Edits go ahead; commands ask first.',
  'machinesAccess.levelDesc.auto': 'The agent asks only when it judges a step risky.',
  'machinesAccess.levelDesc.full-access': "Up to that Mac's own permission setting, full access unless changed there.",
  'machinesAccess.access': 'Access',
  'machinesAccess.accessOf': 'Access on {alias}',
  'machinesAccess.fullAsk': "Sessions there can run up to that Mac's own permission setting, full access unless changed there. Folder trust and new commands still ask you.",
  'machinesAccess.fullYes': 'Allow Full access',
  'machinesAccess.folders': 'Project folders',
  'machinesAccess.foldersCount': 'Folders: {n}',
  'machinesAccess.foldersNone': 'No project folders. A session there starts in a folder you type.',
  'machinesAccess.editFolders': 'Edit folders',
  'machinesAccess.folderLocal': 'Project on this Mac',
  'machinesAccess.folderFor': 'Folder on {alias} for {project}',
  'machinesAccess.folderAdd': 'Add a folder',
  'machinesAccess.folderRemove': 'Remove the folder for {project}',
  'machinesAccess.foldersSave': 'Save folders',
  'machinesAccess.foldersBad': 'Each folder is a full path on {alias}, starting with /, without . or .. or a / at the end.',
  'machinesAccess.noProjects': 'Add a project on this Mac first; its sessions on {alias} then start in the folder you give here.',
  'machinesAccess.more': 'More',
  'machinesAccess.editAddress': 'Edit address',
  'machinesAccess.newHere': 'New session here',
  'machinesAccess.typeFolder': 'Type a folder…',
  'machinesAccess.startFolder': 'Folder to start in',
  'machinesAccess.setFailed': '{alias} is paired at Approval required with no project folders: its access and folders were not saved.',
  'machinesAccess.retry': 'Retry',
  'machinesAccess.steps': 'Pair a machine, step {n} of 4',
  'machinesAccess.step': '{n}. {name}',
  'machinesAccess.step.address': 'Address',
  'machinesAccess.step.verify': 'Verify',
  'machinesAccess.step.access': 'Access',
  'machinesAccess.step.folders': 'Project folders',
  'machinesAccess.back': 'Back',
  'machinesAccess.continue': 'Continue',
  'machinesAccess.pairGo': 'Pair machine',
  'machinesAccess.verifyNote': 'Test is optional; Continue works without it.',
  'machinesAccess.rule': 'Folder trust questions and new-command approvals stay yours on every machine, at every level.',
  'machinesAccess.accessNote': 'This sets the highest access allowed on that machine. Folder trust questions and new-command approvals stay yours on every machine, at every level.',
  'machinesAccess.recommended': 'Recommended',
  'machinesAccess.runOn': 'Run on',
  'machinesAccess.option': '{alias} · {level}',
  'machinesAccess.optionDown': '{alias} · {level} (not connected)',
  'machinesAccess.section': 'Paired machines',
  'machinesAccess.open': 'Open {alias}',
  'machinesAccess.none': 'No paired machines.',
  'machinesAccess.err.older': '{alias} runs an older Nunchiro that cannot keep this machine’s access level. Update Nunchiro there (Settings > Machines shows the command).',
  'machinesAccess.err.capped': 'This machine is capped below Full access, and the start’s arguments set their own permission. Remove them, or raise the machine’s access in Settings > Machines.',
  'machinesAccess.err.home': 'Home sessions start only on their own Mac, unless the machine has Full access.',
  'machinesAccess.err.folders': 'A project folder is not a full plain path. Use paths that start with /, without . or .. or a / at the end.',
};

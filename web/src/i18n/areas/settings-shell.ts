// Phase 3 settings shell: the names of the rail's five sections that no earlier page used (General and Appearance reuse
// `settings.page.*`). English only until the pre-release pass adds the other seven.
declare module '../index' {
  interface AreaKeys {
    'settings.shell.accounts': true;
    'settings.shell.machines': true;
    'settings.shell.safety': true;
  }
}

export const en = {
  'settings.shell.accounts': 'Accounts & Models',
  'settings.shell.machines': 'Machines',
  'settings.shell.safety': 'Safety & Trust',
};

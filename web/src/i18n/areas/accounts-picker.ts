// Phase 3 PR 2: the one default picker (Provider, Model, Thinking) on Settings > Accounts & Models > Providers, and the
// provider rows' new lines. English only until the owner's translation pass (web/tests/i18n-pending.json).
declare module '../index' {
  interface AreaKeys {
    'picker3.provider': true;
    'picker3.model': true;
    'picker3.thinking': true;
    'picker3.signInModels': true;
    'picker3.followsAgent': true;
    'picker3.noModel': true;
    'picker3.notReady': true;
    'picker3.pending': true;
    'picker3.approve': true;
    'picker3.signIn': true;
    'picker3.linkTeam': true;
    'picker3.linkAssistants': true;
    'picker3.linkUsage': true;
    'picker3.useAsDefault': true;
    'picker3.addToggle': true;
  }
}

export const en = {
  'picker3.provider': 'Provider',
  'picker3.model': 'Model',
  'picker3.thinking': 'Thinking',
  'picker3.signInModels': 'Sign in to load models',
  'picker3.followsAgent': 'Each new session follows the agent it starts with',
  'picker3.noModel': 'A terminal has no model',
  'picker3.notReady': 'Not ready',
  'picker3.pending': 'New sessions start with the first agent in the list until this one is ready.',
  'picker3.approve': 'Approve',
  'picker3.signIn': 'Sign in',
  'picker3.linkTeam': 'Worker models: Team',
  'picker3.linkAssistants': 'Assistant model: Assistants',
  'picker3.linkUsage': 'Usage',
  'picker3.useAsDefault': 'Use as default for new sessions',
  'picker3.addToggle': 'Show or hide the add-an-agent tiles',
};

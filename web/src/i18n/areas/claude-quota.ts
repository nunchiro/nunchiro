// OD28-01h: Claude usage from Anthropic (usage/ClaudeQuota.tsx). English only.
declare module '../index' {
  interface AreaKeys {
    'claudeQuota.label': true;
    'claudeQuota.desc': true;
    'claudeQuota.failed': true;
  }
}
export const en = {
  'claudeQuota.label': 'Ask Anthropic for Claude usage',
  'claudeQuota.desc': 'Reads your Claude sign-in on this Mac to ask Anthropic for your usage. Nothing is stored except the numbers.',
  'claudeQuota.failed': 'Claude usage not updated: {reason}',
};

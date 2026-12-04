// FINAL-SPEC §3.4 & Commit 9: Theme sits at the bottom of Appearance (order: 90), below Chat text (10) and Diff view (20).
import { ThemePage } from '../settings/theme/ThemePage';
import { registerSettingsSection } from './registry';

registerSettingsSection({
  page: 'appearance',
  id: 'appearance.theme',
  order: 90,
  render: ({ t, core, settings, update }) => <ThemePage t={t} core={core} settings={settings} update={update} />,
});

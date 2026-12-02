// Phase 3 (settings shell): the Settings rail has five sections. Every page that existed before (a built-in one or a
// registered one) keeps its id, its component and its search fields; this file only says which section hosts it and in
// what order. A stored `settingsPage`, a palette command or a deep link still names the old page id: `sectionOf` finds
// the section and SettingsView opens that page's fold inside it. Nothing is deleted: a page that is not listed here
// (a feature registered later) is hosted by General.
import type { Key } from '../../i18n';

export const SECTION_IDS = ['general', 'accounts', 'machines', 'safety', 'appearance'] as const;
export type SectionId = (typeof SECTION_IDS)[number];

export interface SectionDef {
  id: SectionId;
  title: Key;
  /** The page whose fold opens when the rail button is pressed. */
  home: string;
  /** A page id the rail tile borrows its icon from (settings/shell/NavIcon.tsx). */
  icon: string;
  /** The hosted pages, in the order their folds are drawn. */
  pages: string[];
}

export const SECTIONS: SectionDef[] = [
  { id: 'general', title: 'settings.page.general', home: 'general', icon: 'general', pages: ['general', 'onboarding', 'inapp-browser', 'alerts', 'keys', 'notes', 'git', 'projects', 'history', 'about'] },
  { id: 'accounts', title: 'settings.shell.accounts', home: 'providers', icon: 'providers', pages: ['providers', 'usage', 'extensions', 'team', 'plugins'] },
  { id: 'machines', title: 'settings.shell.machines', home: 'machines', icon: 'machines', pages: ['machines', 'browser'] },
  { id: 'safety', title: 'settings.shell.safety', home: 'assistants', icon: 'permissions', pages: ['assistants', 'permissions', 'libraries'] },
  { id: 'appearance', title: 'settings.page.appearance', home: 'appearance', icon: 'appearance', pages: ['appearance', 'terminal', 'layout'] },
];

const HOST = new Map(SECTIONS.flatMap((s) => s.pages.map((p) => [p, s.id] as const)));

/** The section that hosts `page`; a page no section lists is General's. */
export const sectionOf = (page: string): SectionId => HOST.get(page) ?? 'general';

/** The pages of `section` that exist now (`all` is the live page list), in fold order; General ends with any unlisted page. */
export function pagesIn(section: SectionId, all: string[]): string[] {
  const listed = SECTIONS.find((s) => s.id === section)!.pages.filter((p) => all.includes(p));
  return section === 'general' ? [...listed, ...all.filter((p) => !HOST.has(p))] : listed;
}

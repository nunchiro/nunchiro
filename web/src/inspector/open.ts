// Asks to show the Inspector at a section (the composer's context ring asks for Context). The rails open the widget on
// the event (layout/useRails.tsx); the widget reads the section once, whether it was open already or mounts for it.
export const INSPECTOR_OPEN = 'nunchiro:inspector.open';
export type InspectorSection = 'context' | 'lineage';
let wanted: InspectorSection | null = null;
/** No section: the Inspector opens where it was (a split pane's ⓘ, OD28-01e). */
export function openInspector(section?: InspectorSection) {
  wanted = section ?? null;
  window.dispatchEvent(new CustomEvent(INSPECTOR_OPEN, { detail: { section } }));
}
/** Asks for the Files widget (the machine line's Show folder); it shows the folder of the session in view. Not
 *  `nunchiro:files.open`, which opens one file in a tab. */
export const FILES_SHOW = 'nunchiro:files.show';
export const showFiles = () => window.dispatchEvent(new CustomEvent(FILES_SHOW));
/** The section the last ask named, once. */
export function takeSection(): InspectorSection | null {
  const s = wanted;
  wanted = null;
  return s;
}

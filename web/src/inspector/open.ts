// Asks to show the Inspector at a section (the composer's context ring asks for Context). The rails open the widget on
// the event (layout/useRails.tsx); the widget reads the section once, whether it was open already or mounts for it.
export const INSPECTOR_OPEN = 'nunchiro:inspector.open';
export type InspectorSection = 'context' | 'lineage';
let wanted: InspectorSection | null = null;
export function openInspector(section: InspectorSection) {
  wanted = section;
  window.dispatchEvent(new CustomEvent(INSPECTOR_OPEN, { detail: { section } }));
}
/** The section the last ask named, once. */
export function takeSection(): InspectorSection | null {
  const s = wanted;
  wanted = null;
  return s;
}

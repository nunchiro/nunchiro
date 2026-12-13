// SET-IA-01 (OD-12): the Claude Studio design concept as two opt-in catalogue themes, one dark and one light. They are
// plain themes over the design book's roles (themes/derive.ts turns background, foreground and cursor into --page, --panel,
// --text and the warm accent): no page carries a token override of its own. The terracotta accent is the cursor colour, which
// the chat accent follows. Neither is a default (OD-8: the Mac default theme changes in UI-TP2), so they are listed after the
// bundled catalog and found by Show all or a search. "Claude Studio" is a codename (mobile-and-approvals spec §3.1): the
// cards carry Nunchiro names. The colours live in the two Ghostty files beside this one, like any catalogue palette.
import warmCharcoal from './warm-charcoal.ghostty?raw';
import stoneLight from './stone-light.ghostty?raw';
import type { ThemePick } from './nunchiro';
import { parseGhostty } from './ghostty';

export const CLAUDE_STUDIO_THEMES: ThemePick[] = [
  { id: 'catalog:Warm Charcoal', name: 'Warm Charcoal', colors: parseGhostty(warmCharcoal) },
  { id: 'catalog:Stone Light', name: 'Stone Light', colors: parseGhostty(stoneLight) },
];

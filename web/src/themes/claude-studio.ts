// Warm Charcoal and Stone Light, the default dark and light themes (SET-IA-01 added them as the Claude Studio design
// concept; the owner made them the defaults 2026-12-13). They are plain themes over the design book's roles
// (themes/derive.ts turns background, foreground and cursor into --page, --panel, --text and the warm accent): no page
// carries a token override of its own. The terracotta accent is the cursor colour, which the chat accent follows.
// "Claude Studio" is a codename (mobile-and-approvals spec §3.1): the cards carry Nunchiro names. The palettes are data
// in claude-studio.json: settings.ts needs them for DEFAULTS and specs import it under Node, which cannot load a `?raw`
// file, while colour literals in a .ts file fail the raw-literal ratchet.
import palettes from './claude-studio.json' with { type: 'json' };
import type { ThemePick } from './nunchiro';

export const STONE_LIGHT_PICK: ThemePick = { id: 'catalog:Stone Light', name: 'Stone Light', colors: palettes['Stone Light'] };
export const WARM_CHARCOAL_PICK: ThemePick = { id: 'catalog:Warm Charcoal', name: 'Warm Charcoal', colors: palettes['Warm Charcoal'] };
/** Light first: the gallery and the slot lists open with these, before the Nunchiro pair and the lazy catalog. */
export const CLAUDE_STUDIO_THEMES: ThemePick[] = [STONE_LIGHT_PICK, WARM_CHARCOAL_PICK];

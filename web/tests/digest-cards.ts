// Lead structure m5 F3: the specs written before the Digest test the cards themselves (a stall, a failed run, a memory
// to tidy, an open loop, a bot's offer, a lead's role). They set every Digest group back to Card first, as the user can
// in Settings > General > What comes to you; home-digest.spec.ts tests the Digest.
import type { Core, test } from './fixtures';
import { owner } from './leader-990';

const GROUPS = ['merged', 'reviews', 'schedules', 'notes', 'stalls', 'suggestions'];
export const cardsAsBefore = (core: Core) => GROUPS.forEach((g) => owner(core, { op: 'task', operation: 'digest-group', text: `${g} card` }));
/** In a spec file: every test there starts with the groups as cards. */
export const cardsInThisFile = (t: typeof test) => t.beforeEach(({ core }) => cardsAsBefore(core));

// Shipped Sunlit PixelBot 256x256 PNG portraits and shared portrait prompt builder.
import botDesignerPng from './avatars/bot-designer.png';
import errandRunnerPng from './avatars/errand-runner.png';
import kuvisPng from './avatars/kuvis.png';
import morningChiefPng from './avatars/morning-chief.png';
import nightlyAuditPng from './avatars/nightly-audit.png';
import prWatcherPng from './avatars/pr-watcher.png';
import receiptsClerkPng from './avatars/receipts-clerk.png';
import releaseNotesPng from './avatars/release-notes.png';
import researcherPng from './avatars/researcher.png';

export type S01Avatar = {
  slug: string;
  label: string;
  archetype: string;
  palette: string;
  src: string;
};

export const S01_AVATARS: readonly S01Avatar[] = [
  { slug: 'kuvis', label: 'Chief', archetype: 'Cream Ceramic Square-Bot + gold crown', palette: 'Warm Cream & Gold', src: kuvisPng },
  { slug: 'bot-designer', label: 'Bot Designer', archetype: 'Ginger Cat Artisan + terracotta beret', palette: 'Peach-Orange & Terracotta', src: botDesignerPng },
  { slug: 'pr-watcher', label: 'PR Watcher', archetype: 'Cobalt Round-Dome Radar-Bot + cyan goggles', palette: 'Cobalt Blue & Mint-Cyan', src: prWatcherPng },
  { slug: 'nightly-audit', label: 'Nightly Audit', archetype: 'Indigo Barn Owl + crescent moon', palette: 'Deep Indigo & Amber', src: nightlyAuditPng },
  { slug: 'release-notes', label: 'Release Notes', archetype: 'Sage-Green Forest Sprout Spirit + quill', palette: 'Sage-Olive Green', src: releaseNotesPng },
  { slug: 'morning-chief', label: 'Morning', archetype: 'Sunny Honey-Yellow Morning Chick + sunrise', palette: 'Honey Yellow & Apricot', src: morningChiefPng },
  { slug: 'receipts-clerk', label: 'Receipts Clerk', archetype: 'Cocoa Tanuki Bookkeeper + emerald visor', palette: 'Warm Brown & Emerald', src: receiptsClerkPng },
  { slug: 'errand-runner', label: 'Errand Runner', archetype: 'Coral-Red Messenger Fox + sky neckerchief', palette: 'Coral-Red & Sky-Blue', src: errandRunnerPng },
  { slug: 'researcher', label: 'Researcher', archetype: 'Plum & Brass Clockwork Lens-Automaton + monocle', palette: 'Plum-Violet & Brass', src: researcherPng },
];

const BY_SLUG = new Map(S01_AVATARS.map((a) => [a.slug, a]));

const TEMPLATE_AVATAR_FALLBACK: Readonly<Record<string, string>> = {
  'workspace-cleanup': 'nightly-audit',
  'service-watcher': 'pr-watcher',
  'evening-chief': 'morning-chief',
  'open-loops': 'receipts-clerk',
  'change-watcher': 'researcher',
  'pr-closer': 'pr-watcher',
  'docs-sync': 'release-notes',
  triage: 'errand-runner',
  'bug-investigation': 'nightly-audit',
  'dependency-updates': 'receipts-clerk',
  'design-director': 'bot-designer',
  'security-redteam': 'nightly-audit',
  'system-architect': 'researcher',
  'qa-breaker': 'pr-watcher',
  'perf-sre': 'pr-watcher',
  'product-strategist': 'morning-chief',
  'deep-researcher': 'researcher',
  'media-writer': 'release-notes',
  'agent-smith': 'bot-designer',
  'release-guardian': 'receipts-clerk',
};

export function bundledAvatarFor(slug: string): S01Avatar | undefined {
  return BY_SLUG.get(slug) ?? BY_SLUG.get(TEMPLATE_AVATAR_FALLBACK[slug] ?? '');
}

/** Builds one shared Sunlit PixelBot portrait prompt for user-chosen agents or external generators. */
export function buildS01PortraitPrompt(opts: {
  botId: string;
  botName: string;
  botJob?: string;
  otherBots: { name: string; archetype?: string }[];
}): string {
  const taken = opts.otherBots.length > 0
    ? opts.otherBots.map((b) => (b.archetype ? `- ${b.name}: ${b.archetype}` : `- ${b.name}`)).join('\n')
    : '- (no other bots on this team yet)';
  const method = [
    'Generation method:',
    '- If you have an image generation tool, generate the 256x256 PNG directly.',
    '- Otherwise (code-only session), write a small Python or Node script that draws a crisp 32x32 pixel-art portrait matrix and upscales it 8x with nearest-neighbor scaling (no smoothing/antialiasing) to a 256x256 PNG (<= 256 KiB).',
    `- Save the PNG locally inside the workspace (e.g. ./bot-portrait-${opts.botId}.png) and run: nunchiro bot face propose ${opts.botId} <png-path>`,
  ].join('\n');

  return [
    `Create a profile portrait for the Nunchiro bot "${opts.botName}" (id: ${opts.botId}).`,
    opts.botJob ? `Role / job: ${opts.botJob}` : '',
    '',
    'Style: Sunlit PixelBot',
    '- Coarse chunky 24x24 to 32x32 pixel-art grid, razor-sharp square pixels, zero anti-aliasing, zero blur.',
    '- Warm dark-espresso pixel outline (RGB 43,36,30; never pure black RGB 0,0,0).',
    '- Warm sunlit daylight palette (sky gradient RGB 137,196,223 to 207,232,239 or warm sunrise/twilight matching the role, warm cream highlight RGB 250,240,218) with puffy cream-white pixel clouds along the bottom.',
    '- Framing: centered head + tiny neck/collar stub only (~60-65% of the frame). NO arms, NO hands, NO full body, NO text/letters/numbers, NO baked-in frames or borders.',
    '- Output: 256x256 PNG, <= 256 KiB.',
    '',
    'Team diversity (pick a distinct creature/automaton silhouette + dominant hue + one tiny floating pixel charm different from these existing bots):',
    taken,
    '',
    method,
    'After proposing, wait for the owner to click Use portrait on the card (or refine based on feedback).',
  ]
    .filter((line, idx, arr) => !(line === '' && arr[idx - 1] === ''))
    .join('\n');
}

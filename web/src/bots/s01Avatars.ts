// Shipped Sunlit PixelBot 256x256 PNG portraits and shared portrait prompt builder.
import ciBuildDoctorPng from './avatars/ci-build-doctor.png';
import migrationGuardianPng from './avatars/migration-guardian.png';
import botDesignerPng from './avatars/bot-designer.png';
import errandRunnerPng from './avatars/errand-runner.png';
import kuvisPng from './avatars/kuvis.png';
import morningChiefPng from './avatars/morning-chief.png';
import nightlyAuditPng from './avatars/nightly-audit.png';
import prWatcherPng from './avatars/pr-watcher.png';
import receiptsClerkPng from './avatars/receipts-clerk.png';
import releaseNotesPng from './avatars/release-notes.png';
import researcherPng from './avatars/researcher.png';
import workspaceCleanupPng from './avatars/workspace-cleanup.png';
import serviceWatcherPng from './avatars/service-watcher.png';
import eveningChiefPng from './avatars/evening-chief.png';
import openLoopsPng from './avatars/open-loops.png';
import changeWatcherPng from './avatars/change-watcher.png';
import prCloserPng from './avatars/pr-closer.png';
import docsSyncPng from './avatars/docs-sync.png';
import triagePng from './avatars/triage.png';
import bugInvestigationPng from './avatars/bug-investigation.png';
import dependencyUpdatesPng from './avatars/dependency-updates.png';
import designDirectorPng from './avatars/design-director.png';
import securityRedteamPng from './avatars/security-redteam.png';
import systemArchitectPng from './avatars/system-architect.png';
import qaBreakerPng from './avatars/qa-breaker.png';
import perfSrePng from './avatars/perf-sre.png';
import productStrategistPng from './avatars/product-strategist.png';
import deepResearcherPng from './avatars/deep-researcher.png';
import mediaWriterPng from './avatars/media-writer.png';
import agentSmithPng from './avatars/agent-smith.png';
import releaseGuardianPng from './avatars/release-guardian.png';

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
  { slug: 'workspace-cleanup', label: 'Workspace Cleanup', archetype: 'Dewdrop with leaf cap and broom', palette: 'Mint & Leaf Green', src: workspaceCleanupPng },
  { slug: 'service-watcher', label: 'Service Watcher', archetype: 'Beacon robot with lantern', palette: 'Cream & Amber', src: serviceWatcherPng },
  { slug: 'evening-chief', label: 'Evening Chief', archetype: 'Twilight rabbit with lantern', palette: 'Lavender & Peach', src: eveningChiefPng },
  { slug: 'open-loops', label: 'Open Loops', archetype: 'Red panda with scroll', palette: 'Rust & Cream', src: openLoopsPng },
  { slug: 'change-watcher', label: 'Change Watcher', archetype: 'Frog with spyglass', palette: 'Mint & Brass', src: changeWatcherPng },
  { slug: 'pr-closer', label: 'PR Closer', archetype: 'Shiba with stamp', palette: 'Honey & Red', src: prCloserPng },
  { slug: 'docs-sync', label: 'Docs Sync', archetype: 'Crested bird with pencil', palette: 'Periwinkle & Cream', src: docsSyncPng },
  { slug: 'triage', label: 'Triage', archetype: 'Hedgehog with flag', palette: 'Chestnut & Orange', src: triagePng },
  { slug: 'bug-investigation', label: 'Bug Investigation', archetype: 'Antenna bot with magnifier', palette: 'Olive & Gold', src: bugInvestigationPng },
  { slug: 'dependency-updates', label: 'Dependency Updates', archetype: 'Hooded squirrel with gear', palette: 'Teal & Copper', src: dependencyUpdatesPng },
  { slug: 'design-director', label: 'Design Director', archetype: 'Flamingo with paintbrush', palette: 'Rose & Peach', src: designDirectorPng },
  { slug: 'security-redteam', label: 'Security Red Team', archetype: 'Armored robot with shield', palette: 'Crimson & Gold', src: securityRedteamPng },
  { slug: 'system-architect', label: 'System Architect', archetype: 'Drafting robot with set square', palette: 'Slate & Brass', src: systemArchitectPng },
  { slug: 'qa-breaker', label: 'QA Breaker', archetype: 'Badger with hard hat and wrench', palette: 'Charcoal & Yellow', src: qaBreakerPng },
  { slug: 'perf-sre', label: 'Performance SRE', archetype: 'Blue jay with stopwatch', palette: 'Cyan & Silver', src: perfSrePng },
  { slug: 'product-strategist', label: 'Product Strategist', archetype: 'Llama with compass', palette: 'Cream & Ochre', src: productStrategistPng },
  { slug: 'deep-researcher', label: 'Deep Researcher', archetype: 'Octopus diver with book', palette: 'Teal & Brass', src: deepResearcherPng },
  { slug: 'media-writer', label: 'Media Writer', archetype: 'Bird with clapperboard', palette: 'Berry & Cream', src: mediaWriterPng },
  { slug: 'agent-smith', label: 'Agent Smith', archetype: 'Smith robot with hammer', palette: 'Copper & Gold', src: agentSmithPng },
  { slug: 'release-guardian', label: 'Release Guardian', archetype: 'Hooded bear with glowing staff', palette: 'Forest Green & Brown', src: releaseGuardianPng },
  { slug: 'ci-build-doctor', label: 'CI & Build Doctor', archetype: 'Medic robot with a wrench', palette: 'Cream & Mint', src: ciBuildDoctorPng },
  { slug: 'migration-guardian', label: 'Migration & Data Guardian', archetype: 'Hard-hat robot with a key', palette: 'Slate Blue & Gold', src: migrationGuardianPng },
];

const BY_SLUG = new Map(S01_AVATARS.map((a) => [a.slug, a]));

export function bundledAvatarFor(slug: string): S01Avatar | undefined {
  if (slug === 'daily-chief') return BY_SLUG.get('morning-chief');
  if (slug === 'pr-manager') return BY_SLUG.get('pr-watcher');
  return BY_SLUG.get(slug);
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

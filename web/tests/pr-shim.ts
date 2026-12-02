// The PR view's fake gh (pr-view.spec.ts, themes-sweep.spec.ts): a shim on the core's PATH answers view, diff and list
// from fixed JSON and logs every argv line, so a test sees exactly what gh was asked.
import fs from 'node:fs';
import path from 'node:path';
import type { PrItem } from '../src/api';

export const URL = 'https://github.com/develku/nunchiro/pull/12';
export const HEAD = '0123456789abcdef0123456789abcdef01234567';
export const item = (n: number, o: Partial<PrItem>): PrItem => ({
  repo: 'develku/nunchiro',
  number: n,
  title: `PR ${n}`,
  url: `https://github.com/develku/nunchiro/pull/${n}`,
  draft: false,
  author: 'develku',
  updated_at: `2026-10-3${n % 10}T10:00:00Z`,
  review: '',
  mergeable: 'MERGEABLE',
  checks: 'pending',
  ...o,
});
export const LIST = [
  item(1, { draft: true, review: 'APPROVED', checks: 'pass' }),
  item(2, { checks: 'fail', review: 'APPROVED' }),
  item(3, { checks: 'pass' }),
  item(4, { review: 'APPROVED', checks: 'pass' }),
  item(5, {}),
  item(6, { mergeable: 'CONFLICTING', checks: 'pass' }),
];

const VIEW = {
  number: 12, title: 'Add the PR view', url: URL, state: 'OPEN', isDraft: false, author: 'develku', body: 'Body <b>not html</b>',
  createdAt: '2026-10-30T10:00:00Z', headRefOid: HEAD, headRefName: 'herdr/v25-pr-view', baseRefName: 'main',
  reviewDecision: 'APPROVED', mergeable: 'MERGEABLE', additions: 3, deletions: 1, labels: ['ui'], requested: ['bob'],
  latest: [{ who: 'amy', state: 'APPROVED' }], checks: [{ status: 'COMPLETED', conclusion: 'SUCCESS', state: '' }],
  commits: [{ at: '2026-10-30T10:01:00Z', who: 'develku', text: 'first commit' }],
  comments: [{ at: '2026-10-30T10:03:00Z', who: 'bob', text: 'looks fine' }],
  reviews: [{ at: '2026-10-30T10:02:00Z', who: 'amy', state: 'APPROVED', text: '' }],
  files: [{ path: 'web/src/pr/PrView.tsx', additions: 3, deletions: 1 }],
};
// gh pr list answers in the `--jq` shape (the core rolls checks up from contexts).
const ghList = LIST.map((p) => ({
  number: p.number, title: p.title, url: p.url, isDraft: p.draft, author: p.author, updatedAt: p.updated_at,
  reviewDecision: p.review, mergeable: p.mergeable,
  checks: p.checks === 'pass' ? [{ status: 'COMPLETED', conclusion: 'SUCCESS', state: '' }] : p.checks === 'fail' ? [{ status: 'COMPLETED', conclusion: 'FAILURE', state: '' }] : [{ status: 'IN_PROGRESS', conclusion: '', state: '' }],
}));

export const ISSUE_URL = 'https://github.com/develku/nunchiro/issues/41';
// gh issue list and view answer in the `--jq` shape too (pr/issues.rs).
const ISSUES = [
  { number: 41, title: 'Crash when the tree is empty', url: ISSUE_URL, author: 'amy', updatedAt: '2026-11-02T10:00:00Z', labels: ['bug'], comments: 1 },
  { number: 40, title: 'Older issue', url: 'https://github.com/develku/nunchiro/issues/40', author: 'bob', updatedAt: '2026-11-01T10:00:00Z', labels: [], comments: 0 },
];
const ISSUE = {
  number: 41, title: 'Crash when the tree is empty', url: ISSUE_URL, state: 'OPEN', author: 'amy', body: 'Steps <b>not html</b>',
  createdAt: '2026-11-02T10:00:00Z', labels: ['bug'], comments: [{ at: '2026-11-02T11:00:00Z', who: 'bob', text: 'same here' }],
};

export const GITLAB_ISSUE_URL = 'https://gitlab.com/acme/tools/app/-/issues/7';
// glab answers in GitLab's own issue objects (`--output json`); `view --comments` adds the notes under "Notes".
const GL_ISSUE = {
  id: 901, iid: 7, project_id: 5, title: 'GitLab login breaks', description: 'Login <i>not html</i>', state: 'opened',
  created_at: '2026-11-03T09:00:00.000Z', updated_at: '2026-11-03T10:00:00.000Z', labels: ['gl-bug'],
  author: { id: 1, username: 'carol', name: 'Carol' }, user_notes_count: 1, web_url: GITLAB_ISSUE_URL,
};
const GL_NOTES = [
  { id: 1, body: 'added ~gl-bug label', author: { username: 'carol' }, created_at: '2026-11-03T09:30:00.000Z', system: true },
  { id: 2, body: 'seen on staging', author: { username: 'dave' }, created_at: '2026-11-03T11:00:00.000Z', system: false },
];

/** A fake `glab` on the core's PATH, signed in to gitlab.com only, logging every argv line as `shim` does for gh. */
export function glabShim(home: string) {
  fs.writeFileSync(path.join(home, 'glab-issues'), JSON.stringify([GL_ISSUE]));
  fs.writeFileSync(path.join(home, 'glab-issue'), JSON.stringify({ ...GL_ISSUE, Notes: GL_NOTES }));
  fs.writeFileSync(
    path.join(home, 'bin/glab'),
    `#!/bin/sh\nprintf '%s|' "$@" >> '${home}/glab-runs'\nprintf '\\n' >> '${home}/glab-runs'\ncase "$1 $2" in\n  'auth status') echo '  ✓ Logged in to gitlab.com as carol' >&2 ;;\n  'issue view') /bin/cat '${home}/glab-issue' ;;\n  'issue list') /bin/cat '${home}/glab-issues' ;;\n  *) exit 1 ;;\nesac\n`,
    { mode: 0o700 },
  );
  return () => (fs.existsSync(path.join(home, 'glab-runs')) ? fs.readFileSync(path.join(home, 'glab-runs'), 'utf8').split('\n').filter(Boolean) : []);
}

/** After `shim`: `gh issue list` finds no open issue (the Issues tab's empty state). */
export const noIssues = (home: string) => fs.writeFileSync(path.join(home, 'gh-issues'), '[]');

export function shim(home: string) {
  fs.writeFileSync(path.join(home, 'gh-view'), JSON.stringify(VIEW));
  fs.writeFileSync(path.join(home, 'gh-list'), JSON.stringify(ghList));
  fs.writeFileSync(path.join(home, 'gh-issues'), JSON.stringify(ISSUES));
  fs.writeFileSync(path.join(home, 'gh-issue'), JSON.stringify(ISSUE));
  fs.writeFileSync(
    path.join(home, 'bin/gh'),
    `#!/bin/sh\nprintf '%s|' "$@" >> '${home}/gh-runs'\nprintf '\\n' >> '${home}/gh-runs'\ncase "$1 $2" in\n  'issue view') /bin/cat '${home}/gh-issue' ;;\n  'issue list') /bin/cat '${home}/gh-issues' ;;\n  *' view') /bin/cat '${home}/gh-view' ;;\n  *' diff') printf '+added line\\n-removed line\\n' ;;\n  *' list') /bin/cat '${home}/gh-list' ;;\nesac\n`,
    { mode: 0o700 },
  );
  return () => (fs.existsSync(path.join(home, 'gh-runs')) ? fs.readFileSync(path.join(home, 'gh-runs'), 'utf8').split('\n').filter((l) => l.startsWith('pr|') || l.startsWith('issue|')) : []);
}

// Claude transcripts on disk, as History lists them (history-1073.spec.ts, and the themes sweep).
import fs from 'node:fs';
import path from 'node:path';
import type { Core } from './fixtures';

const rec = (o: object) => JSON.stringify(o) + '\n';
/** Claude transcripts `<stem>.jsonl` recorded in `project` (the stem is the conversation id), one minute apart. */
export function transcripts(core: Core, project: string, ...stems: string[]) {
  const dir = path.join(core.home, 'claude-home/projects', `-${path.basename(project)}`);
  fs.mkdirSync(dir, { recursive: true });
  stems.forEach((stem, i) => {
    const f = path.join(dir, `${stem}.jsonl`);
    fs.writeFileSync(f, rec({ type: 'user', cwd: project, message: { role: 'user', content: `talk ${stem}` } }));
    const at = new Date(Date.now() - (i + 1) * 60_000);
    fs.utimesSync(f, at, at);
  });
}

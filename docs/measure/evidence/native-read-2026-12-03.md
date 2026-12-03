# Native read, 2026-12-03 (delta keys since 2026-11-30)

Separate native-quality read of every English key added or changed after the 2026-11-30 full-catalogue read
(`docs/i18n/native-read-2026-11-30.md`), covering the commit range `0388b51..14b38b91d` on `main` (GitLab issues,
empty-state copy, remote file view, Claude folder-trust prompt, Antigravity sign-in and managed runtime installer,
Phase 3 Settings shell, Accounts & Models picker, Machines & Access, stuck-session copy, merge-card hints, and the
two command-palette split-tab titles).

Scope: **117 delta keys** across **22 area files** (**819 translated strings** across all 7 non-English languages),
read against the English source, `docs/i18n-terms.md`, and sibling keys in the same area files. All 6,427 English keys
remain at **100% coverage** across all 7 languages with `web/tests/i18n-pending.json` absent and zero missing,
duplicate, or orphan keys.

| | ko | ja | zh-Hans | zh-Hant | es | fr | pt |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Delta keys reviewed | 117 | 117 | 117 | 117 | 117 | 117 | 117 |
| Coverage (all 6,427 keys) | 100% | 100% | 100% | 100% | 100% | 100% | 100% |
| Lines fixed in this read | 17 | 12 | 11 | 7 | 9 | 9 | 6 |

## Kinds of fix, all languages

- **Stale / truncated English updates restored (all 7 languages, 35 strings):** five keys whose English text had been
  expanded after the 11-30 pass still held their older shorter text in every non-English locale:
  - `digest.empty` (`digest.ts`): restored the second sentence explaining what appears in Digest (merges, reviews,
    schedule runs, suggestions).
  - `lead.rules.familyNote` (`lead-rules.ts`): updated from the pre-folder-trust copy ("With only one signed in…") to
    match the current English ("where that agent is signed in and already trusted in the folder. Otherwise a fresh
    session of the agent that wrote it reviews.").
  - `pnotes.decisionsEmpty`, `pnotes.roadmapEmpty`, `pnotes.progressEmpty` (`project-notes.ts`): restored the second
    sentence on each empty state using the file's own settled terms (`decisionsNote`, `roadmapCardLine`, `progressNote`).
- **Meaning & command accuracy:** fixed Chinese split-tab commands (`settings.kbd.cmd.tab.split.right`/`.down`) that had
  dropped "Move" and read like "Split tab", and fixed French stuck-session copy that said "restarts" instead of
  "runs again" / "resumes".
- **Terms, grammar, punctuation & register:** aligned terminology with `docs/i18n-terms.md` and sibling keys across
  `accounts-picker.ts`, `machines-access.ts`, `chat.ts`, `main-window.ts`, `leader.ts`, `notes.ts`, `providers-acp.ts`,
  `providers-update.ts`, and `settings.ts`.

## Korean (ko) — 17 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `picker3.signInModels`: completed the clipped note with the standard request ending (`…하세요` -> `모델을 불러오려면 로그인하세요`).
- `settings.kbd.cmd.tab.split.right`/`.down`: used the catalogue noun `분할 창` (`탭을 오른쪽 분할 창으로 이동`,
  `탭을 아래쪽 분할 창으로 이동`), matching `settings.kbd.cmd.split.close`.
- `notes.merge.hostGone`: replaced the mid-sentence English colon with a natural Korean sentence break.
- `acpLogin.badPaste`, `acpLogin.pasteRejected`, `providerUpdate.runtimeReplaceCli`: smoothed literal/colloquial wording
  (`통째로` -> `전체`, `그 리디렉션 URL을 받아들이지` -> `해당 리디렉션 URL을 수락하지`, `명령이 교체되고` -> `명령을 대체하며`).
- `machinesAccess.foldersBad`, `machinesAccess.err.folders`: removed curly quotes around the literal path tokens `.` and
  `..` per `docs/i18n-terms.md` and smoothed `전체 일반 경로` -> `완전한 일반 경로`.
- `machinesAccess.setFailed`, `machinesAccess.err.home`: quoted `“승인 필요”` for clarity and replaced stiff
  `전체 권한이 있지 않은 한 자기 Mac에서만` with `전체 권한이 없는 한 해당 Mac에서만`.

## Japanese (ja) — 12 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `picker3.signInModels`: completed the clipped note in polite UI register (`モデルを読み込むにはログインしてください`).
- `picker3.useAsDefault`, `machinesAccess.newHere`: aligned `新規セッション` -> `新しいセッション`, matching
  `picker3.followsAgent`, `picker3.pending`, `tree.newSession`, and `schedule.newSession`.
- `chat.held.stuck`, `knock.why.stuck`: matched `未配信` with `配信されます` (`再び動き出すと配信されます`).
- `lead.freshAgentStuck`, `notes.merge.hostGone`: replaced mid-sentence English colons (`：`) with full stops (`。`) per
  the Japanese punctuation rule.
- `machinesAccess.err.home`: rewrote literal `それ自身の Mac` as natural `その Mac 本体`.

## Simplified Chinese (zh-Hans) — 11 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `settings.kbd.cmd.tab.split.right`/`.down`: restored the missing "Move" verb (`将选项卡向右拆分` -> `将选项卡移至右侧拆分`,
  `将选项卡向下拆分` -> `将选项卡移至下方拆分`).
- `machinesAccess.thisMac`, `machinesAccess.thisMacLine`, `machinesAccess.folderLocal`: unified `这台 Mac` across the
  file (matching `tree.thisMac`, `smallRows.thisMac`, and `machinesAccess.noProjects`) and distinguished `Local` as `本地`.
- `machinesAccess.err.home`: smoothed literal `其自己的 Mac` -> `其所属的 Mac`.

## Traditional Chinese (zh-Hant) — 7 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `settings.kbd.cmd.tab.split.right`/`.down`: restored the missing "Move" verb (`將選項卡向右分割` -> `將選項卡移至右側分割`,
  `將選項卡向下分割` -> `將選項卡移至下方分割`).

## Spanish (es) — 9 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `chat.held.stuck`, `knock.why.stuck`: restored the missing reflexive pronoun (`el agente reanude` ->
  `el agente se reanude`), matching `mw.stuckTip`.
- `machinesAccess.foldersNone`: used the natural subjunctive for an indefinite folder (`en una carpeta que escribes` ->
  `en la carpeta que escribas`).
- `settings.kbd.cmd.tab.split.down`: smoothed `una división debajo` -> `una división abajo`.

## French (fr) — 9 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `chat.held.stuck`, `knock.why.stuck`, `mw.stuckTip`: replaced `redémarrera` / `redémarre` ("restarts") with
  `reprendra` / `reprenne` ("runs again" / "resumes") so the stuck-process copy stays accurate.
- `machinesAccess.err.capped`: clarified `relevez l’accès` -> `relevez le niveau d’accès`, matching `machinesAccess.err.older`.

## Portuguese (pt) — 6 fixes

- Restored the updated English sentences in `digest.empty`, `lead.rules.familyNote`, `pnotes.decisionsEmpty`,
  `pnotes.roadmapEmpty`, and `pnotes.progressEmpty`.
- `machinesAccess.levelDesc.auto-accept-edits`: smoothed abrupt `As edições seguem;` -> `As edições seguem direto;`.

## Kept proper nouns, brand names, and literals

Unchanged across all 7 languages in the delta keys, matching `docs/i18n-terms.md` and `web/tests/i18n-six-english-910.spec.ts`:

- Product, brand, and platform names: `Nunchiro`, `Claude`, `Codex`, `Google`, `GitHub`, `GitLab`, `Mac`.
- CLI tools, branch names, file names, and protocol literals: `glab`, `main`, `MEMORY.md`, `URL`, `http://127.0.0.1`,
  `/`, `.`, `..`.
- Placeholders preserved verbatim with identical multiplicity across all 8 languages: `{alias}`, `{level}`, `{n}`,
  `{name}`, `{project}`, `{version}`, `{size}`, `{done}`, `{total}`.

# Native read, 2026-11-30 (version 0.1.0 translation pass)

The one translation pass planned for the fixed 0.1.0 version. Every English key (6,220) now has a line in all seven
languages, and each language's whole catalogue (`web/src/i18n/areas/*.ts`) was then read end to end as a native speaker
would, in three parts per language. docs/i18n-terms.md stayed the rule book: its settled terms were followed, never
reversed. `palette.kw.*` search words were not reworded.

Coverage (scripts/measure/scorecard.py `locale_coverage`, share of English keys per language):

| | ko | ja | zh-Hans | zh-Hant | es | fr | pt |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Before | 79.8% | 79.8% | 79.8% | 79.8% | 79.8% | 79.8% | 79.8% |
| After | 100% | 100% | 100% | 100% | 100% | 100% | 100% |
| Lines added | 1,258 | 1,258 | 1,258 | 1,258 | 1,258 | 1,258 | 1,258 |
| Lines changed in the read | 283 | 223 | 300 | 290 | 198 | 239 | 184 |

The parts were then compared with each other, and where two parts chose different words for one English term the
catalogue was made to use one (the last change counts above include those).

## Kinds of fix, all languages

- Lines whose meaning had drifted from the English: the Home area renamed Assistants ("Main assistant", "the
  Assistants room"), "Phone and web access" (it had been "browser access"), "Remove from Nunchiro" (it had said "from the
  tree"), the usage pace bar turning yellow (it said orange), the Strict way of working, the Team view (it said Room).
- Parts of the English that a line had dropped or added: the send-now command's "Claude takes it at its next step",
  the two brief setup steps in the Assistants mode note, the macOS once-per-page browser question, "move or rename" for
  a CLI conflict, extra words the English never had (agent dots, a key passphrase, "and conversations").
- Stiff or machine-like lines rewritten as a native UI says them; fragments made sentences where the English is one.
- The language's own rules from docs/i18n-terms.md applied where lines had slipped (punctuation, spacing, quotes,
  request and confirm forms, the Korean placeholder particles, key names).
- One English term, one word, across the whole catalogue.

## Korean (ko)

- Main assistant is `기본 비서` (was `Home 리더`, `Home의 비서실장` in places); the Assistants room is `비서 대화방`.
- Phone and web access is `휴대폰과 웹 접근` everywhere (was `브라우저 접근` in three lines).
- Remove is `제거`, requests end in `…하세요`, confirm questions in `…하시겠습니까?`, Edit is `편집`, bars are `바`.
- Same word everywhere: Working `작업 중`, worker `워커`, Show fewer `접기`, Recommended `추천`, Split `분할` (noun
  `분할 창`), prefix key `접두사 키`, Reset to defaults `기본값으로 되돌리기`, Stopped `중지됨` (stale stays `멈춤`),
  the core `백그라운드 서비스`, GitHub CLI named `GitHub CLI(gh)` where English names it.
- Placeholder particles added where a line had a bare `{name}` before a verb.
- New terms: Bot `봇`, Chief `비서실장`, Seat `자리`, Judge `판정자`, Land `반영`, Night tidy `야간 정리`, legend `범례`.

## Japanese (ja)

- Main assistant is `メインのアシスタント`; Assistants is `アシスタント`, not `ホーム`.
- Phone and web access is `スマートフォンと Web からのアクセス`.
- Update is `アップデート`; buttons and labels end on the noun (`巻き戻す`, `フックを追加`, `を表示`, `毎回確認`).
- Full-width `：（）` beside Japanese; a mid-sentence colon copied from English punctuation rewritten as a clause.
- Half-width space before a Latin, number or time placeholder (`{time} に配信`); numbers as digits (`1 つ`).
- SSH, host and credential keys are `鍵` (`ホスト鍵`); API keys stay `API キー`; App is `アプリ`.
- New terms: Bot `ボット` (counted with 体), Seat `席`, Codex reset `リセット券`, Brief `ブリーフ`, Head commit
  `先頭のコミット`.

## Simplified Chinese (zh-Hans)

- Main assistant is `主助理`; the Assistants room `助理聊天室`; `主页` stays only for a browser home page.
- Phone and web access is `手机和网页访问`.
- Needs you (label, chip, count) is `待你处理`; Waiting for you is `等你处理`.
- Pane is `面板` everywhere (11 lines said `窗格`); New X as a command is `新建X`; confirm titles are `要…吗？`.
- Declined-card notes say `你暂缓了…` without quoting the button, as the terms doc says.
- One line was in Traditional Chinese (`建立新專案`) and is now `新建`.
- New terms: Bot `机器人`, Seat `岗位`, Chief `幕僚长`, Land `合入`, Schedules `定时任务`, Image `图片`, Annotate
  `批注`, Changes `更改`.

## Traditional Chinese (zh-Hant)

- Main assistant is `主要助理`; Assistants is `助理`, not `首頁`.
- Phone and web access is `手機與網頁存取` (six lines; the parts had split between it and `瀏覽器存取`).
- Seat is `職位`; the retired `席位` is gone.
- Remove is `移除`; New X as a command is `新增 X`; confirm titles `要…嗎？`; Esc written as English writes it.
- A space beside a Latin placeholder or word (`設定 {label}`, `{n} 天前`); full-width brackets; final `。` restored.
- Same word everywhere: Recommended `建議`, Change `變更`, Try again `重試`, Show fewer `收合`, Matches `符合項目`,
  Not now `暫不`, Ask now `立即詢問`, approved `核准`.

## Spanish (es)

- Main assistant is `Asistente principal`; Assistants is `Asistentes` where the English now says Assistants (lines whose
  English still says Home keep `Inicio`).
- Phone and web access is `Acceso desde el teléfono y la web`.
- Session states agree with `sesión` (`fallida`, `terminada`, `inactiva`); Diff stays the pane's name (`Vista Diff`).
- Remove takes `Quitar` for things that only leave a list; capitals and full stops follow the label rule.
- Same word everywhere: Composer `campo de escritura`, Brief `encargo`, sandbox `sandbox`, Git push `hacer push`, skill
  masculine, Head commit `Último commit`, Alerts `Alertas`, Needs you `Te necesita`.

## French (fr)

- Main assistant is `assistant principal`; Assistants replaces the old `Accueil` where the English says Assistants.
- Phone and web access is `Accès depuis le téléphone et le Web` (the parts had split with `Accès navigateur`).
- Needs you is `a besoin de vous` in every label and count; Waiting for you is `attend votre réponse`.
- Typographic apostrophe in the lines that still had `'`; `Une à la fois` agreement and other typos.
- Same word everywhere: Schedules `Planifications`, Calendar `agenda` (Apple's app stays `Calendrier`), the user's
  prompt `message`, Built in `Intégré`, Remove worktree `Supprimer`, menu bar `barre des menus`, build masculine.
- New terms: Seat `poste`, Lead `Responsable`, Chief `Chef`, Place `lieu`, Land `intégrer`, Stalled `bloqué`.

## Portuguese (pt)

- Main assistant is `Assistente principal`; Assistants is `Assistentes`.
- Phone and web access is `Acesso por celular e web` (six lines).
- Search is `Buscar`, signed in is `Conectado`, sign in button `Entrar`, as the terms doc says.
- "You said not now to …" rewritten as `Você respondeu “Agora não” …`; "X ago" is `há X` everywhere; idle `inativo`.
- Gate (board stage) is `Verificação`; Stuck is `Sem progresso` (stale stays `parado`); Seat `posto`; Worker `executor`;
  usage resets `redefine`; skill masculine.


## Lines added after the merge with main

Main added twelve English lines for the Diff panel's own commit (the Commit buttons that ask an agent, the commit
message box, the progress and result lines, and five "Not committed" errors). Each is translated in all seven
languages with the words the same panel already uses:

- Commit stays the Git word of each catalogue: ko `커밋`, ja `コミット`, zh `提交`, es/fr/pt `commit` (es `hacer commit`,
  fr `faire un commit`, pt `fazer commit`).
- "Not committed: …" follows the "Not pushed: …" lines beside it (ko `커밋하지 않음:`, ja `コミットされませんでした：`,
  zh `未提交：`, es `No se hizo commit:`, fr `Commit non effectué :`, pt `Commit não feito:`).
- The branch-moved error copies the push version's head word and "Look again" ending in each language.
- Repository is the catalogue's word: `저장소`, `リポジトリ`, `仓库`, `儲存庫`, `repositorio`, `dépôt`, `repositório`.
- The palette's Move tab to split right/below titles are now catalogue lines in all eight languages.
- `claude mcp add NAME` shows the placeholder NAME (and COMMAND) in each language's own word.
- The Try line no longer quotes the English test prompt (pt had translated it, though the agent gets it in English): it says a
  short test message is sent and the one-word answer `ready` is awaited.
- es `lead.freshLost` says `Aún puede abrirse`.

## Digest lines added after the second merge with main

Main added the Home Digest (84 lines in `digest.ts`). They use the catalogue's existing words: Card (`카드`, `カード`,
`卡片`, `tarjeta`, `carte`, `cartão`), Outbox, Needs you, Not now, Run again, Keep it on, Done close it, Schedules, Trigger,
Bot, Lead, role, the Lead rules "Into main: ask me" and "Task work: ask me", and "Before an unattended run" with its
direction card. Digest is `요약`, `ダイジェスト`, `摘要`, `Resumen`, `Résumé`, `Resumo`; Went wrong is `문제 발생`, `失敗`,
`出错`/`出錯`, `Salió mal`, `Échecs`, `Deu errado`; the Codex reset ticket follows zh-Hant `重置券`.

## Left for later

- Translations were read as text, not on screen: long lines (for example the Japanese and French names of the Phone
  and web access page) were not checked for fit beyond the existing text-fit and clip specs.
- A few cross-catalogue terms each reader left as they were because changing one part only would split them:
  zh-Hant `完全取用磁碟` (Apple writes `完整磁碟取用權限`), zh-Hant `指標`/`游標`, ko `두 번 클릭`/`더블클릭`,
  pt `Esperando`/`Aguardando`, fr `en cours`/`au travail` for Working.

## Delta addendum, 2026-12-02–2026-12-03 (merges with main and review polish)

The third and fourth merges with `main` brought 26 English keys that had no line in any language yet (182 lines
added across the seven languages). Twenty-three came first: Antigravity sign-in with a pasted redirect URL (`acpLogin.*`, 7 keys), the ACP runtime install
(`providerUpdate.runtime*`, 8 keys), the folder-trust question (`decisions.trustAsk`, `decisions.trustWhy`), the empty
chat that waits for an answer (`chat.empty.waitAnswer`), the remote-session file view lines (`files.remoteNotYet`,
`files.remoteTooLarge`), the `glab` answer error (`err.h.glabAnswer`), the empty plugin catalogue
(`plugins.browse.none`) and the singular Digest line count (`digest.lines.one`). The Settings shell (#400) then added
the rail names `settings.shell.accounts`, `.machines` and `.safety` (`계정 및 모델`, `アカウントとモデル`, `账户与模型`,
`帳戶與模型`, `Cuentas y modelos`, `Comptes et modèles`, `Contas e modelos`; `안전 및 신뢰`, `安全と信頼`, `安全与信任`,
`安全與信任`, `Seguridad y confianza`, `Sécurité et confiance`, `Segurança e confiança`; Machines follows `page.machines`).

The fifth merge with `main` brought 77 Phase 3 Settings/Accounts/Machines and stuck-session keys (539 lines added across
the seven languages, from #402, #403 and #405): the Accounts picker (`picker3.*`, 15 keys in `accounts-picker.ts`),
Machines & Access (`machinesAccess.*`, 57 keys in `machines-access.ts`), and five stuck-session lines
(`chat.held.stuck`, `knock.why.stuck`, `lead.freshAgentStuck`, `mw.status.stuck`, `mw.stuckTip`).

The sixth merge with `main` (post-#410 rollup, #410 and #412) added 5 new keys across all seven languages
(`home.empty.how`, `lead.rules.cardReadFirst`, `notes.merge.noJudge`, `notes.merge.hostGone`, `schedule.card.readFirst`)
and updated `memory.topics.none` across all seven languages.

With these merges and the two command-palette titles wired through `t(...)` at `web/src/chrome/commands.ts:400`
(`settings.kbd.cmd.tab.split.right` and `settings.kbd.cmd.tab.split.down`), the catalogue stands at **6,426 English keys**
with **100% coverage across all seven languages** (1,463 lines added per language relative to `main`: 1,461 formerly
pending keys plus the 2 new split-tab command keys). `web/tests/i18n-pending.json` stays deleted: no key is pending.

The delta lines use the catalogue's existing words and `docs/i18n-terms.md`: sign in is `로그인`,
`ログイン`, `登录`/`登入`, `iniciar sesión`, `connexion`, `entrar`/`login`; runtime is `런타임`, `ランタイム`, `运行时`,
`執行階段`, `entorno de ejecución`, `environnement d’exécution`, `ambiente de execução`; hooks are `훅`, `フック`, `钩子`,
`掛鉤` and `hooks`; the zh-Hant send button is `傳送`. The separate native read of all 117 delta keys across the seven languages was completed in `docs/measure/evidence/native-read-2026-12-03.md`.

Review polish applied after the delta merges:
- `ko` `settings.kbd.cmd.composer.steerNow`: restored the full parenthetical explanation matching English and the other
  six locales ("Claude takes it at its next step; other agents stop the running turn").
- `usage.reset.agentTitle`: kept the brand name `Codex` in `ko`, `ja`, `es` and `pt`, matching `zh-Hans`, `zh-Hant` and `fr`.
- `pt` `usage.reset.rule.codex_error`: capitalized `"o codex"` to `"O Codex"`.
- `notes.rolePh`: kept the literal role IDs (`reviewer, builder…`) in `ko` and `es` per `docs/i18n-terms.md`, matching
  `ja`, `zh-Hans`, `zh-Hant`, `fr` and `pt`.
- `schedule.projectHint`: kept the literal sample path `/path/to/project` in `es`, `fr` and `pt`, matching `ko`, `ja`,
  `zh-Hans`, `zh-Hant` and `firstrun.folderPlaceholder`.

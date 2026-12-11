# Claude Code instructions

Read and follow `AGENTS.md` and `ARCHITECTURE.md` before making changes; they define the repository layout, crate/layer boundaries, docs (`docs/product.md`, `docs/cli.md`, `docs/agents.md`), checks, ratchets, and protected measurement files (`scripts/measure/scorecard.py`, `scripts/measure/paint.py`, `web/measure/paint.spec.ts`).
Inside a Nunchiro session, run build and test commands through `sh scripts/test.sh <cmd>` (for example `sh scripts/test.sh cargo nextest run --workspace`), run `pnpm -C web typecheck` for `web/` changes, and keep commits, PR text, and files public-safe (`sh scripts/check-personal-data.sh --all`, `scripts/check-messages.sh`).

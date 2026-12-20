# Agents Nunchiro lists

Generated from `crates/nunchiro-core/src/acp/known.toml` by `scripts/gen-agents-doc.py`; do not edit by hand.
Settings > Accounts offers these in its add tiles. Nunchiro types an install command into a terminal tab and
never runs it. Costs were read on each vendor's page on the date shown; prices change, so the link is the reference.

| Agent | ACP command | Install | Sign in | Cost | Checked |
|---|---|---|---|---|---|
| OpenCode | `opencode acp` | `curl -fsSL https://opencode.ai/install \| bash` | `opencode auth login` | Free models: Free models are offered for a limited time. Other models are paid per use. ([plans](https://opencode.ai/docs/zen/)) | 2026-11-27 |
| Cursor | `agent acp` | `curl https://cursor.com/install -fsS \| bash` | `agent login` | Free plan, limited: The Free plan has limited agent requests. Whether it covers the CLI is not confirmed. ([plans](https://cursor.com/pricing)) | 2026-11-27 |
| Grok | `grok agent stdio` |  |  | Cost not checked |  |
| Antigravity | `agy acp` | `curl -fsSL https://antigravity.google/cli/install.sh \| bash` |  | Free plan, limited: The Free tier has a weekly agent quota. Pro and Ultra come with Google AI plans. ([plans](https://antigravity.google/pricing)) | 2026-11-27 |
| Hermes | `hermes acp` | `curl -fsSL https://hermes-agent.nousresearch.com/install.sh \| bash` | `hermes model` | Your own model: Runs on a model you connect. What it costs depends on that provider. ([plans](https://portal.nousresearch.com)) | 2026-11-27 |

API key services that run through OpenCode: OpenRouter.

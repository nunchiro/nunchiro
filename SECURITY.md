# Security

Please report a security problem privately: open this repository's **Security** tab and choose **Report a
vulnerability**. Do not open a public issue for it.

Include what you did, what happened, your macOS version and the output of `nunchiro --version`. If you attach a
`nunchiro diagnose` bundle, read it first: it removes secrets it knows about, but it can still hold paths and project
names.

## Supported versions

Nunchiro is pre-release. Only the latest commit of `main` gets fixes. There is no stable release yet.

## Security model in short

- **Enforced:** the main app has no entitlements. Mac app control runs in a separate signed helper with limited leases
  and a global stop (`⌃⌥⌘.`). Protected paths need a review in every review mode.
- **Trusted:** macOS, your user account, the agent tools you signed in, and your own approvals.
- **Not covered:** what AI vendors do with your data, a compromised Mac, and malicious code you let an agent run.
  Project sessions are not sandboxed by default.

The full model is in [docs/security-architecture.md](docs/security-architecture.md).

## Scope

In scope: the Nunchiro app, Nunchiro Hands, the `nunchiro` command and its background service, and the update path.

Out of scope: the agents Nunchiro runs (Claude Code, Codex and others). Report a problem in an agent to its vendor.
Nunchiro runs agents as your user, with the permissions you give them.

What Nunchiro sends over the network is listed in [PRIVACY.md](PRIVACY.md).

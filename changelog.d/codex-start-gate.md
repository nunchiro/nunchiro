- A first message to a Codex seat no longer goes in before Codex's own folder
  question. When Codex's config does not list the seat's folder as trusted,
  the message waits until the start is over: the agent's first turn began,
  or 20 seconds passed with no question on the screen. A seat in a folder
  that Codex already trusts takes its first message at once, as before.
- While such a message waits, the chat says "Waiting for the agent to finish
  starting" (English only for now).
- In that time a window's terminal also keeps back its automatic answers
  (colours, device reports), so such a Codex start shows Codex's default
  colours.

---
title: Install
---

# Install

## What you need

- A Mac with Apple silicon. Intel Macs and older macOS versions are not tested.
- Claude Code (`claude`) or Codex (`codex`), installed and signed in. Nunchiro uses them as they are.
- Git. If it is missing, run `xcode-select --install` in Terminal.

## Download

Download [Nunchiro.dmg](https://github.com/nunchiro/nunchiro/releases/latest/download/Nunchiro.dmg) from the
[latest release](https://github.com/nunchiro/nunchiro/releases/latest). If the link answers "Not Found", no build has
been published yet: [build it from source](https://github.com/nunchiro/nunchiro#install-from-source) instead.

The download is signed with a Developer ID and notarized by Apple, so macOS opens it without a warning.

## First open

1. Open `Nunchiro.dmg` and drag Nunchiro to the Applications folder.
2. Open Nunchiro from Applications. macOS asks once whether to open an app downloaded from the internet: press Open.
3. Nunchiro starts its background service and opens the setup page. Go on with [First run](first-run.md).

If your projects are on an external disk, or in Desktop, Documents or Downloads, macOS may first keep the agents from
reading them. The session then shows "Permission needed": press Open Settings, allow Nunchiro under Removable Volumes
(or the folder in question), then press Restart session.

## Updates

The downloaded app checks for a newer release by itself. When one is ready, the status bar shows "New build
*version* ready · Install and restart". Press it to update in place; your sessions keep running through the update.
If sessions are working, it asks once first. "Later" hides that version. To look for one now, press "Check now" in
Settings > About > Updates, or run "Check for updates" from the command palette (⌘K).

An update is installed only when its signature matches the key the app was built with.

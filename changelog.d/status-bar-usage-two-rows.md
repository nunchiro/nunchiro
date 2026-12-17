- The status bar's usage shows two thin rows per provider: the 5-hour and weekly windows, or a Claude model window such
  as Fable, with one shared reset time when both reset together. Codex reset tickets show as a small "↺1" chip.
- Antigravity's limits are now in the status bar and its popover. Both groups show side by side; a used-up group shrinks
  to one chip. With more than two groups, the bar shows the two most used and counts the rest. The bar shows the last
  reading Nunchiro kept; Refresh asks `agy` for a new one, and keeps the old one if that fails.
- An old reading is dimmed on the bar instead of printing "as of" there; the popover says when it was made and lists
  every window.
- The Usage page no longer counts an Antigravity window whose reset has passed, and a reading from an earlier day shows
  its date.

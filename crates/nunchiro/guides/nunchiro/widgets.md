# Nunchiro: widgets

## Widgets

When the user asks for a widget (a small panel in the Nunchiro window that shows a command's output), make a script
widget: run `nunchiro widget new <name>` (a-z, 0-9, `-`, `_`), then edit `widget.sh` in the folder it prints
(`~/.nunchiro/widgets/<name>/`). The script prints text, or JSON; a JSON array of objects shows as a table. It runs in a
sandbox with `$NUNCHIRO_CACHE` as its own cache (the only place it may write; `$HOME` is empty and new each run), the project folder in
`$NUNCHIRO_PROJECT_DIR` (read only) and `$NUNCHIRO_CONTEXT`, a JSON file with project names and the session list. To
reach the network, list exact host names in `network` in `widget.toml`; every other host is blocked. Runtimes that
start children with `posix_spawn` fail; plain `/bin/sh` scripts work. Set `interval` (seconds, at least 10) if it should
refresh. Never run `nunchiro widget allow`: only the user approves, in the window or their own terminal, and any later
edit asks them again. Script widgets run only while the user has `script_widgets` on in settings.json (off until a
security review; a run says `script widgets are off`); never turn it on yourself. Tell the user the widget is ready
to allow.

A web widget (only when the user asks for a page rather than command output, and only once they have turned on
`web_widgets` in settings.json) is a folder with `kind = "web"` and `entry = "index.html"` in `widget.toml`: one
self-contained HTML file, no other file is served. It runs sandboxed with no network except `https://` to the exact
hosts in `network`, and talks to Nunchiro only through `parent.postMessage({nunchiro: 1, id, method, params}, '*')`:
`context` returns project names and the session list; `act` with `{text, session: "<label>"}` or
`{text, start: "claude"}` asks the user in the widget header first and sends only if they click Send. Keep act text
one line of at most 1000 characters with single spaces (no newline, tab, other space characters or runs of
spaces); anything else is refused. The reply comes
back as a message `{nunchiro: 1, id, ok}` or `{nunchiro: 1, id, error}`.

### Page data

A web widget may show one built-in page: add `page = "<page id>"` to its `widget.toml` (the user approves it with the
widget, and changing it asks them again). Then `data`, with no `params`, returns `{page, data_hash, data}`: that
page's current data, read only. Call it again to see new data (at most once a second); a changed `data_hash` means the
data changed, and the widget is not reloaded. `data` with any `params`, or for a widget that names no page, is refused.
Treat page data as text (`textContent`), never `innerHTML`: the page's bot writes it.

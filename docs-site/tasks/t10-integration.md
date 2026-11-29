---
title: Add an MCP server or a skill
---

# Add an MCP server or a skill

## An MCP server, from its install line

1. Copy the server's `claude mcp add NAME -- COMMAND` line (most servers publish one).
2. Paste it into a session's composer (⌘V). A row offers: Add MCP server "NAME".
3. Press **Add and restart session**. The session restarts with the server and keeps its conversation.

If the session is busy, the row offers **Add for new sessions**: the server reaches sessions started from then on.

Only a pasted line of a local server (one that runs a command) shows the offer. A remote (http or sse) server is not
added this way, and values passed with `-e` or `--env` are not added.

## In Settings

Settings (⌘,) > **Skills & hooks** lists the MCP servers your agents already have and the ones added for Nunchiro
sessions. Under MCP servers, give a server name and command and press **Add for Nunchiro sessions**, for all projects
or one.

Skills: a custom skill is a folder in the skills folder that page names. A new folder stays off until you turn it on
there. Changes reach the next session that starts.

[All tasks](../index.md)

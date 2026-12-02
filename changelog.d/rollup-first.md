- The new trigger form shows each caption in full ("Pull requests", "Project folder", "Before it starts") instead of
  cutting it short. The Digest says "1 line" for one line. Night tidy's card stays readable in the narrow sidebar,
  and a board question's full text opens in the middle of the window, not in its top-left corner. History's counts, days and run lengths and a queued message's time are readable (they were
  under 4.5:1).
- A new trigger's form keeps each field's note under the field instead of squeezing it into the label column, and a
  bot's Memory tab draws its Night tidy choice (Follow, On, Off) as the same switch row as the rest of Settings. History's empty hint is readable (it was under 4.5:1).
- Nunchiro does less work while sessions are idle: it no longer re-reads an idle session's sub-agents every 5 seconds.
- Agents in a Nunchiro session load the artifacts skill again before they write a report or diagram, so the file
  shows in the chat instead of a scratch folder. The nunchiro skill now names the plain shell worker
  (`agent start --kind shell`).
- Tab now reaches a closed fold at the end of Bots, Settings or the Board (such as "Models and limits" and "Memory"). A bot
  removed while its page is open returns you to the list's first bot, and a chat that opens while you are in the Team
  view's tabs no longer takes your place there.
- In the Bots view, keyboard users keep their place: opening a bot moves to its name, saving or cancelling its SOUL returns to Edit,
  and Back returns to that bot's row. Opening the Team view again keeps focus on its selected tab.

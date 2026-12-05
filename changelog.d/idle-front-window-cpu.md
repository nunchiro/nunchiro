- A Nunchiro window left in front uses much less CPU while nobody types: after 10 seconds without input, the blinking
  text cursor in the message box or settings search rests (macOS redrew the window for every step of its fade). The
  field keeps its focus and its text; the next key, click, scroll or mouse move brings the cursor back, and that key is
  typed as usual, Korean input included.
- The menu bar count and the Dock badge now follow the open window's own updates instead of asking the core every
  second, so they change sooner and an idle Nunchiro wakes less.

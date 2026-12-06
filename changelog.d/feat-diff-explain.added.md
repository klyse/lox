- **`lox config diff`** opens the diff in the browser (`$BROWSER` when set; pipes, scripts and sessions without a display
  get the text): every changed logic page drawn at its real
  layout, with added, removed and changed blocks and wires coloured, removed parts as ghosts, zoom and pan. Beside it
  the change is told as numbered stories: for every affected input the formula before and after (through new
  And/Or/Not gates, multiplexers and inverted inputs) and one line on what it means ("now only if also: NOT …",
  "now also when: …", "now through …", and read backwards "no longer needs: …"). Clicking a story highlights its
  blocks and wires
- **`lox config diff --text`** (`-t`) prints the same in the terminal: the stories, the changed settings, then the
  details; `-o json` includes the stories as `explained` and never opens a browser

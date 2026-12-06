- `lox config diff` opens the diff in the browser: every changed logic page drawn at its real layout, with added,
  removed and changed blocks and wires coloured, removed parts as ghosts, zoom and pan. Beside it the change is
  told as numbered stories: for every affected input the formula before and after (through new And/Or/Not
  gates, multiplexers and inverted inputs) and a one-line meaning ("now only if also: NOT …", "now also when: …").
  Clicking a story highlights its blocks and wires
- `lox config diff --text` (`-t`) prints the same in the terminal: the stories, the changed settings, then the
  details; `-o json` includes the stories as `explained`

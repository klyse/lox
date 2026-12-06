- **`lox config diff`** opens the diff in the system's browser when run from a terminal with a display; pipes,
  scripts and SSH sessions get the text. The page tells the change as numbered stories: for every affected input
  the formula before and after, drawn as a small circuit (And/Or/Not gates, multiplexers, inverted inputs), and one
  line on what it means ("now only if also: NOT …", "now also when: …", "now through …", and read backwards "no
  longer needs: …"). A second tab draws every changed logic page at its real layout, with added, removed and
  changed blocks and wires coloured, removed parts as ghosts, zoom and pan; picking a story highlights its blocks
  and wires
- **`lox config diff --text`** (`-t`) prints the same in the terminal: the stories, the changed settings, then the
  details; `-o json` includes the stories as `explained` and never opens a browser

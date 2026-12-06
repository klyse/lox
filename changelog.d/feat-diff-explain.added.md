- `lox config diff --explain` (`-e`) tells what a change does before listing it: changes are grouped into
  numbered stories, each showing for every affected output the formula before and after (through new And/Or/Not
  gates, multiplexers and inverted inputs) and a one-line meaning ("now only if also: NOT …", "now also when: …"),
  followed by the changed settings
- `lox config diff --html FILE [--open]` writes a self-contained page: every changed page drawn at its real
  layout with added, removed and changed blocks and wires coloured, removed parts as ghosts, zoom and pan, and
  the stories in a sidebar; clicking a story highlights its blocks and wires and zooms to them

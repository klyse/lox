# `lox config diff` fixtures

A made-up greenhouse ("Gartenhaus"), before and after one change. The change touches every kind of
explanation `lox config diff` gives, so `tests/config_diff.rs` reads them end to end:

| Page | Change | Explained as |
|---|---|---|
| Heizung | the pump gets a new AND with an inverted over-temperature `2Point` | now only if also: NOT … |
| Heizung | the warning light gets a new OR with the same over-temperature | now also when: … |
| Heizung | the controller target goes through a new multiplexer (holiday → frost setpoint) | was always …; now … while … |
| Heizung | the controller hysteresis 1 → 0.5 | a setting |
| Bewässerung | an inverted lock input gets a new OR (rain or wind) | now only if also: NOT Wind |
| Bewässerung | a monoflop between release and valve is removed | no longer through … |

Read backwards (after → before), every line says what was taken away.

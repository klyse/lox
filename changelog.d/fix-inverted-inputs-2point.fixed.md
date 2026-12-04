- **`lox config diff` and `lox config wiring`** show inverted inputs (`Inv` in Loxone Config) as `NOT`, so a wire
  into a negated input no longer reads like a plain one. An unwired inverted input reads as the parameter value 1,
  and the diff lists the non-default parameters of blocks it adds

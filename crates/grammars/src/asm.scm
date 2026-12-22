; The grammar calls every word a register, so their names decide.
((reg) @variable.special
  (#match? @variable.special "^(?i:r[0-9]+|sp|lr|pc|ip|fp|sl|[sd][0-9]+|[amx][0-9]+|ra|zero|[ma]psr|xpsr|primask|basepri|faultmask|control|msp|psp)$"))
[(line_comment) (block_comment)] @comment
(string) @string
[(int) (float)] @number
(label [(ident) (word)] @function)
(meta kind: (_) @type)
(instruction kind: (_) @keyword)
(const name: (word) @constant)

[
  "/delete-node/"
  "/delete-property/"
  "/dts-v1/"
  "/include/"
  "/memreserve/"
  "/omit-if-no-ref/"
  "#define"
  "#undef"
  "#include"
  "#if"
  "#elif"
  "#else"
  "#endif"
  "#ifdef"
  "#ifndef"
] @keyword
(comment) @comment
(string_literal) @string
(system_lib_string) @string
(integer_literal) @number
(byte_string_literal) @number
(unit_address) @number
(property name: (_) @property)
(property label: (_) @function)
(node name: (_) @type)
(node label: (_) @function)
(call_expression function: (_) @function)
; The names of a header, such as GPIO_ACTIVE_LOW.
((identifier) @constant
  (#match? @constant "^[A-Z][A-Z0-9_]+$"))
(reference) @variable.special

; After the queries of tree-sitter-linkerscript, with the names of the editor.
(comment) @comment
(number) @number
(quoted_symbol) @string
(filename) @string.special
(attributes) @attribute

["ENTRY" "SECTIONS" "AT" "OVERLAY" "NOCROSSREFS" "MEMORY" "PHDRS" "FILEHDR" "ASSERT"] @keyword
["KEEP" "PROVIDE" "PROVIDE_HIDDEN"] @function
(call_expression function: (symbol) @function)
["ORIGIN" "org" "o" "LENGTH" "len" "l"] @property
(section_type "(" ["NOLOAD" "DSECT" "COPY" "INFO" "OVERLAY"] @type ")")

(entry_command name: (symbol) @type)
(output_section name: (symbol) @type)
(memory_command name: (symbol) @type)
(phdrs_command name: (symbol) @type)
(region ">" (symbol) @type)
(lma_region ">" (symbol) @type)
(phdr ":" (symbol) @type)
([(symbol) (filename)] @type (#match? @type "^[.]"))
["/DISCARD/" "."] @variable.special

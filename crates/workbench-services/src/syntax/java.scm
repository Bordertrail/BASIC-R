(class_declaration name: (identifier) @type)
(interface_declaration name: (identifier) @type)
(enum_declaration name: (identifier) @type)
(record_declaration name: (identifier) @type)
(annotation_type_declaration name: (identifier) @type)
(constructor_declaration name: (identifier) @type)
(compact_constructor_declaration name: (identifier) @type)
(type_identifier) @type
(method_declaration name: (identifier) @method)
(method_invocation name: (identifier) @method)
(annotation_type_element_declaration name: (identifier) @method)
(method_reference "::" (identifier) @method)
(annotation name: (_) @annotation)
(marker_annotation name: (_) @annotation)
[(line_comment) (block_comment)] @comment
[(string_literal) (character_literal)] @string
[
  (hex_integer_literal) (decimal_integer_literal) (octal_integer_literal) (binary_integer_literal)
  (decimal_floating_point_literal) (hex_floating_point_literal)
] @number
(modifiers [
  "abstract" "default" "final" "native" "non-sealed" "private" "protected" "public"
  "sealed" "static" "strictfp" "synchronized" "transient" "volatile"
] @modifier)
(import_declaration "static" @keyword)
(static_initializer "static" @keyword)
(synchronized_statement "synchronized" @keyword)
(switch_label "default" @keyword)
(annotation_type_element_declaration "default" @keyword)
[
  "assert" "break" "case" "catch" "class" "continue" "do" "else" "enum"
  "exports" "extends" "finally" "for" "if" "implements" "import" "instanceof"
  "interface" "module" "new" "open" "opens" "package" "permits" "provides" "record"
  "requires" "return" "switch" "throw" "throws" "to" "transitive" "try" "uses"
  "when" "while" "with" "yield"
  (boolean_type) (integral_type) (floating_point_type) (void_type)
  (this) (super) (true) (false) (null_literal)
] @keyword

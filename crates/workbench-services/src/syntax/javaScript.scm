(class_declaration name: (_) @type)
(new_expression constructor: (identifier) @type)
(new_expression constructor: (member_expression property: (property_identifier) @type))
(function_declaration name: (identifier) @method)
(function_expression name: (identifier) @method)
(generator_function_declaration name: (identifier) @method)
(generator_function name: (identifier) @method)
(method_definition name: [(property_identifier) (private_property_identifier)] @method)
(variable_declarator name: (identifier) @method
  value: [(arrow_function) (function_expression) (generator_function)])
(pair key: (property_identifier) @method
  value: [(arrow_function) (function_expression) (generator_function)])
(call_expression function: (identifier) @method)
(call_expression function: (member_expression
  property: [(property_identifier) (private_property_identifier)] @method))
(comment) @comment
[(string) (regex)] @string
(template_string ["`" (string_fragment) (escape_sequence)] @string)
(number) @number
["async" "get" "set" "static"] @modifier
[
  "as" "await" "break" "case" "catch" "class" "const" "continue" "debugger" "default"
  "delete" "do" "else" "export" "extends" "finally" "for" "from" "function" "if" "import"
  "in" "instanceof" "let" "new" "of" "return" "switch" "throw" "try" "typeof"
  "var" "void" "while" "with" "yield" (this) (super) (true) (false) (null) (undefined)
] @keyword

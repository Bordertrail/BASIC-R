(class_declaration name: (_) @type)
(function_declaration name: (identifier) @method)
(generator_function_declaration name: (identifier) @method)
(method_definition name: [(property_identifier) (private_property_identifier)] @method)
(variable_declarator name: (identifier) @method
  value: [(arrow_function) (function_expression) (generator_function)])

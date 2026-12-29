[(type_identifier) (predefined_type)] @type
(function_signature name: (identifier) @method)
(method_signature name: (property_identifier) @method)
["declare" "enum" "implements" "interface" "keyof" "namespace" "satisfies" "type"] @keyword
["abstract" "readonly" (accessibility_modifier) (override_modifier)] @modifier
(decorator (identifier) @annotation)
(decorator (call_expression function: (identifier) @annotation))

; What a hunk in Kotlin sits in: classes, interfaces, enums, objects,
; constructors and `init` blocks, functions, type aliases, top-level
; properties and `const val`s. Lambdas, locals, a class's properties and the
; members of object expressions are not definitions, so methods count only in
; the body of a declared type. A node two patterns capture is the first's.

((class_declaration "enum" (type_identifier) @name) @definition.enum (#set! keyword "enum class"))
((class_declaration "class" (type_identifier) @name) @definition.class (#set! keyword "class"))
((class_declaration "interface" (type_identifier) @name) @definition.interface (#set! keyword "interface"))
((object_declaration (type_identifier) @name) @definition.class (#set! keyword "object"))

; A companion object is usually unnamed, and then is known by its keywords.
((companion_object (type_identifier) @name) @definition.class (#set! keyword "companion object"))
((companion_object "object" @name . [":" (class_body)]) @definition.class (#set! keyword "companion"))

((type_alias (type_identifier) @name) @definition.type (#set! keyword "typealias"))

(secondary_constructor "constructor" @name) @definition.constructor
(anonymous_initializer "init" @name) @definition.constructor

; An extension is known by the type it is written on, `String.trimmed`: a
; file often gives several types a function of one name.
([(class_declaration
    [(class_body (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.method)
     (enum_class_body (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.method)])
  (object_declaration
    (class_body (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.method))
  (companion_object
    (class_body (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.method))]
  (#set! keyword "fun"))
([(source_file (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.function)
  (statements (function_declaration receiver: (_)? @extended (simple_identifier) @name) @definition.function)]
  (#set! keyword "fun"))

([(source_file
    (property_declaration
      (modifiers (property_modifier))
      (variable_declaration (simple_identifier) @name)) @definition.constant)
  (object_declaration (class_body
    (property_declaration
      (modifiers (property_modifier))
      (variable_declaration (simple_identifier) @name)) @definition.constant))
  (companion_object (class_body
    (property_declaration
      (modifiers (property_modifier))
      (variable_declaration (simple_identifier) @name)) @definition.constant))]
  (#set! keyword "const val"))
((source_file
  (property_declaration
    (binding_pattern_kind "val")
    receiver: (_)? @extended
    (variable_declaration (simple_identifier) @name)) @definition.constant)
  (#set! keyword "val"))
((source_file
  (property_declaration
    (binding_pattern_kind "var")
    receiver: (_)? @extended
    (variable_declaration (simple_identifier) @name)) @definition.static)
  (#set! keyword "var"))

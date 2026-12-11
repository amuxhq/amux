; Runs after the grammar's own query, so these win where both match.

; The grammar's query captures these whole, which would give a `return`'s
; value, a constructor's parameters and a package's name the colour meant
; for one word of them.
[
  (jump_expression)
  (primary_constructor)
  (package_header)
] @none

; It names the rest of the keywords and literals by capture names only some
; editors know, or leaves them out.
[
  "package"
  "import"
  "return"
  "return@"
  "throw"
  "break"
  "break@"
  "continue"
  "continue@"
  "if"
  "else"
  "when"
  "for"
  "do"
  "while"
  "try"
  "is"
  "in"
  "as"
  "as?"
] @keyword

; These words are also allowed as names, so they count only where the
; grammar reads them as keywords.
(companion_object "companion" @keyword)
(secondary_constructor "constructor" @keyword)
(anonymous_initializer "init" @keyword)
(property_delegate "by" @keyword)
(explicit_delegation "by" @keyword)
(type_constraints "where" @keyword)
(catch_block "catch" @keyword)
(finally_block "finally" @keyword)
(getter "get" @keyword)
(setter "set" @keyword)

(real_literal) @number
(character_literal) @string

; `field` is a keyword only inside an accessor, and an ordinary name (`for
; (field in fields)`) far more often.
((simple_identifier) @none (#eq? @none "field"))

(headline
  stars: (stars) @title.markup
  item: (item)? @title.markup)

((headline item: (item . (expr) @keyword))
  (#any-of? @keyword "TODO" "NEXT" "WAITING"))

((headline item: (item . (expr) @string))
  (#any-of? @string "DONE" "CANCELLED"))

(bullet) @punctuation.list_marker.markup
(checkbox) @constant
; shortcut: timestamps in prose are plain expressions in 1.3.3. Extend coverage when the grammar exposes inline timestamp nodes.
(timestamp) @constant
(tag) @tag

((entry name: (entry_name) @keyword)
  (#match? @keyword "(?i)^(scheduled|deadline|closed)$"))

(property_drawer [":properties:" ":end:"] @keyword)
(property name: (expr) @attribute value: (value)? @string)
(drawer [":" ":end:"] @keyword)
(drawer
  name: (expr) @attribute
  contents: (contents)? @string)

(directive "#+" @punctuation.special name: (expr) @keyword value: (value)? @string)
(formula "#+tblfm:" @keyword)

(block ["#+begin_" "#+end_"] @punctuation.embedded.markup)
(block
  name: (expr) @keyword
  parameter: (expr)* @attribute
  contents: (contents)? @embedded
  end_name: (expr) @keyword)

(dynamic_block ["#+begin:" "#+end:"] @punctuation.embedded.markup)
(dynamic_block
  name: (expr) @keyword
  parameter: (expr)* @attribute
  contents: (contents)? @embedded)

(comment) @comment
(hr) @punctuation.markup

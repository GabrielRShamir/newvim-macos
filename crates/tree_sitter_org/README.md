# Tree-sitter Org

`src/parser.c`, `src/scanner.cc`, and `src/tree_sitter/parser.h` are
unmodified files from the [tree-sitter-org 1.3.3 crate release](https://crates.io/crates/tree-sitter-org/1.3.3).
The crate archive omits `LICENSE`, which is copied from the release's
[upstream commit](https://github.com/milisims/tree-sitter-org/blob/081179c52b3e8175af62b9b91dc099d010c38770/LICENSE).

The local Rust binding uses the workspace's Tree-sitter runtime.

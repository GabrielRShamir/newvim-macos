fn main() {
    println!("cargo:rerun-if-changed=src/parser.c");
    println!("cargo:rerun-if-changed=src/scanner.cc");
    println!("cargo:rerun-if-changed=src/tree_sitter/parser.h");

    cc::Build::new()
        .include("src")
        .file("src/parser.c")
        .compile("tree-sitter-org-parser");

    cc::Build::new()
        .cpp(true)
        .include("src")
        .file("src/scanner.cc")
        .compile("tree-sitter-org-scanner");
}

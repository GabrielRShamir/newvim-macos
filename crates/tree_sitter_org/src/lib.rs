use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_org() -> *const ();
}

pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_org) };

#[cfg(test)]
mod tests {
    #[test]
    fn parses_org_document() {
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&super::LANGUAGE.into()).unwrap();
        let source =
            "* TODO Plan :work:\nSCHEDULED: <2026-12-02 Wed>\n** Details\n- [ ] First step\n";
        let tree = parser.parse(source, None).unwrap();
        assert!(
            !tree.root_node().has_error(),
            "{}",
            tree.root_node().to_sexp()
        );
    }
}

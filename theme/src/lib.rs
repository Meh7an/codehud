//! CodeHUD's design values as Rust constants, generated from `design/tokens/` and
//! `design/designs/`.

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn test_design_tokens_in_checkout_exist() {
        let tokens = Path::new(env!("CARGO_MANIFEST_DIR")).join("../design/tokens/tokens.json");

        assert!(tokens.is_file(), "missing {}", tokens.display());
    }
}

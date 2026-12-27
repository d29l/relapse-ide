//! The Luau grammar, vendored because upstream's build script leaves out its scanner.

use tree_sitter_language::LanguageFn;

unsafe extern "C" {
    fn tree_sitter_luau() -> *const ();
}

pub const LANGUAGE: LanguageFn = unsafe { LanguageFn::from_raw(tree_sitter_luau) };

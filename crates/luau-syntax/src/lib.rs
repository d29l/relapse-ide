//! Syntax errors from Luau's own parser, the one Roblox uses.

use std::{ffi::c_void, ops::Range, slice};

pub struct SyntaxError {
    /// Line and byte column, both from 0.
    pub range: Range<(u32, u32)>,
    pub text: String,
}

#[repr(C)]
struct Place {
    start_line: u32,
    start_column: u32,
    end_line: u32,
    end_column: u32,
}

type Found = unsafe extern "C" fn(*mut c_void, Place, *const u8, usize);

unsafe extern "C" {
    fn luau_syntax_check(source: *const u8, length: usize, context: *mut c_void, found: Found);
}

unsafe extern "C" fn found(context: *mut c_void, place: Place, text: *const u8, length: usize) {
    // SAFETY: `check` passes its list, and the text lives until this returns.
    let (errors, text) = unsafe {
        (
            &mut *context.cast::<Vec<SyntaxError>>(),
            slice::from_raw_parts(text, length),
        )
    };
    errors.push(SyntaxError {
        range: (place.start_line, place.start_column)..(place.end_line, place.end_column),
        text: String::from_utf8_lossy(text).into_owned(),
    });
}

pub fn check(source: &str) -> Vec<SyntaxError> {
    let mut errors = Vec::new();
    // SAFETY: the parser only reads `source`, and calls `found` before it returns.
    unsafe {
        luau_syntax_check(
            source.as_ptr(),
            source.len(),
            (&raw mut errors).cast(),
            found,
        )
    };
    errors
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_errors_where_they_are() {
        assert!(super::check("local a: number = 1\na += 1\nprint(`{a}`)\n").is_empty());
        let errors = super::check("local a = 1\nif a then\n  print(a\nend\n");
        assert_eq!(errors.first().map(|error| error.range.start.0), Some(3));
        assert!(errors[0].text.contains("')'"), "{}", errors[0].text);
    }
}

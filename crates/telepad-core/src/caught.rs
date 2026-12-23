//! A crash (panic) of work on a worker thread becomes an ordinary error
//! (#315), so the page that waits for the answer gets one.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// What the user reads instead of an answer.
pub fn panic_text(p: &(dyn Any + Send)) -> String {
    let why = p
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| p.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown");
    format!("an error inside Telepad stopped this, please report it: {why}")
}

/// Run `work`; when it panics, that is its error.
///
/// `AssertUnwindSafe`: the callers drop, or do not use again, what the work
/// was changing.
pub fn caught<T, E: From<String>>(work: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|p| Err(panic_text(&*p).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_the_error() {
        let ok: Result<i32, String> = caught(|| Ok(1));
        assert_eq!(ok, Ok(1));
        let e: Result<(), String> = caught(|| panic!("made-up {}", 7));
        assert!(e.unwrap_err().ends_with("report it: made-up 7"));
    }
}

//! Shared error-recovery driver for the `.fis`/`.fi` top-level parsers.
//!
//! Both [`super::system::parse`] and [`super::program::parse`] need the same
//! strategy: parse one item at a time, and on a bad item, keep going instead
//! of giving up — record a [`Diagnostic`] and skip to the next `;` so a
//! single typo doesn't hide every other error in the file. Winnow's
//! `repeat`/`separated` stop at the first failure, so there's no built-in
//! combinator for this; it has to be a small driver instead.

use crate::error::Diagnostic;
use crate::parser::lexer::{new_input, ws, Input};
use winnow::combinator::delimited;
use winnow::error::{ContextError, ErrMode};
use winnow::stream::{Location, Stream};
use winnow::Parser;

/// Parse `input` as a sequence of items using `item`, routing each success
/// through `on_item` and recovering from failures by skipping to the next
/// `;`. Returns every [`Diagnostic`] collected — empty means every item
/// parsed cleanly. `on_item` receives the shared error accumulator so
/// cross-item validation (e.g. rejecting a duplicate declaration) can report
/// through the same channel as parse errors.
pub fn parse_with_recovery<'i, T>(
    input: &'i str,
    unexpected_content_msg: &'static str,
    mut item: impl Parser<Input<'i>, T, ErrMode<ContextError>>,
    mut on_item: impl FnMut(T, &mut Vec<Diagnostic>),
) -> Vec<Diagnostic> {
    let mut remaining = new_input(input);
    let mut errors = Vec::new();

    let _ = ws(&mut remaining);

    while !remaining.is_empty() {
        let checkpoint = remaining;
        match delimited(ws, item.by_ref(), ws).parse_next(&mut remaining) {
            Ok(parsed) => on_item(parsed, &mut errors),
            Err(err) => {
                let ctx_err = err.into_inner().expect("complete input");
                let error_byte = remaining.current_token_start();
                let start_byte = checkpoint.current_token_start();
                let span_start = error_byte.max(start_byte);
                let span_end = (span_start + 1).min(input.len());
                errors.push(Diagnostic::new(
                    ctx_err.to_string(),
                    span_start..span_end,
                    input.to_owned(),
                ));
                // Recovery: skip to next ';' from checkpoint
                remaining = checkpoint;
                match remaining.find(';') {
                    Some(pos) => {
                        remaining.next_slice(pos + 1);
                    }
                    None => break,
                }
            }
        }
        let _ = ws(&mut remaining);
    }

    if !remaining.is_empty() && errors.is_empty() {
        let offset = remaining.current_token_start();
        errors.push(Diagnostic::new(
            unexpected_content_msg.to_string(),
            offset..offset + 1,
            input.to_owned(),
        ));
    }

    errors
}

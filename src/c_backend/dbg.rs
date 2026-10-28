//! What a unit prints, as filib's debug calls (`filib/src/dbg.rs`): each
//! value by its type, then the line's end, which writes the line out after
//! the PD's name. A `dbg` statement and the unit's own messages print this
//! way.
//!
//! Through filib, not Microkit's calls: the LLVM backend will print through
//! the same printers, so the two backends' traces compare byte for byte.

use super::machine::c_string;

/// The prototypes of filib's debug calls, which every unit declares.
pub(super) const DECLS: &str = "\
/* fic's debug output (filib): a line's values, then its end. */
void fi_dbg_str(const char *s, size_t len);
void fi_dbg_int(int64_t v);
void fi_dbg_uint(uint64_t v);
void fi_dbg_end(void);
";

/// One value a line prints.
#[derive(Debug, Clone)]
pub(super) enum Print {
    /// Text, as written.
    Text(String),
    /// A signed integer expression, in C.
    Int(String),
    /// An unsigned integer expression, in C.
    Uint(String),
    /// A `bool` expression, in C, printed as `true` or `false` text.
    Bool(String),
}

/// A line of `values` as C statements, the last ending the line.
pub(super) fn line(values: &[Print]) -> Vec<String> {
    values
        .iter()
        .map(|v| match v {
            Print::Text(t) => format!("fi_dbg_str({}, {});", c_string(t), t.len()),
            Print::Int(e) => format!("fi_dbg_int((int64_t)({e}));"),
            Print::Uint(e) => format!("fi_dbg_uint((uint64_t)({e}));"),
            Print::Bool(e) => {
                format!("if ({e}) fi_dbg_str(\"true\", 4); else fi_dbg_str(\"false\", 5);")
            }
        })
        .chain(["fi_dbg_end();".to_owned()])
        .collect()
}

/// A message the unit prints itself, as one line of C.
pub(super) fn message(text: &str) -> String {
    line(&[Print::Text(text.to_owned())]).join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_value_prints_by_its_type_then_the_line_ends() {
        let printed = line(&[
            Print::Text("n=\"".to_owned()),
            Print::Int("n".to_owned()),
            Print::Uint("u".to_owned()),
            Print::Bool("b".to_owned()),
        ]);
        assert_eq!(
            printed,
            [
                "fi_dbg_str(\"n=\\\"\", 3);",
                "fi_dbg_int((int64_t)(n));",
                "fi_dbg_uint((uint64_t)(u));",
                "if (b) fi_dbg_str(\"true\", 4); else fi_dbg_str(\"false\", 5);",
                "fi_dbg_end();",
            ]
        );
        assert_eq!(message("init"), "fi_dbg_str(\"init\", 4); fi_dbg_end();");
        assert_eq!(
            line(&[Print::Text("why??=".to_owned())])[0],
            "fi_dbg_str(\"why\\?\\?=\", 6);",
            "no trigraph"
        );
    }
}

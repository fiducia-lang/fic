//! Minimal s-expression reader for `cake --pancake --explore` output.
//!
//! The `CakeML` compiler's explorer prints every intermediate Pancake program
//! as s-expressions (its `displayLang`). fic reads only the first section,
//! `# initial pancake program`, which is the parsed source before any
//! transformation and still carries the `/@ … @/` annotations as
//! `(annot "@" " … ")` nodes. Annotation strings are printed through
//! `mlstring`'s `escape_str`, so a newline inside a multi-line annotation
//! arrives as the two characters `\n`, a tab as `\t`, and `"`/`\` as
//! `\"`/`\\`; the reader decodes those four escapes.

use anyhow::{anyhow, bail, Result};
use winnow::ascii::multispace0;
use winnow::combinator::{alt, delimited, preceded, repeat, terminated};
use winnow::prelude::*;
use winnow::token::{any, take_till, take_while};

use crate::parser::{Input, PResult};

/// One s-expression node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sexpr {
    /// A bare token: `func`, `seq`, `0x1`, `tally`, `:=`.
    Atom(String),
    /// A double-quoted string, e.g. the text of an annotation.
    Str(String),
    /// A parenthesised list.
    List(Vec<Sexpr>),
}

impl Sexpr {
    /// The token if this node is an atom.
    pub fn as_atom(&self) -> Option<&str> {
        match self {
            Sexpr::Atom(a) => Some(a),
            _ => None,
        }
    }

    /// The contents if this node is a quoted string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Sexpr::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The elements if this node is a list.
    pub fn as_list(&self) -> Option<&[Sexpr]> {
        match self {
            Sexpr::List(items) => Some(items),
            _ => None,
        }
    }

    /// `true` if this node is a list whose first element is the atom `head`.
    pub fn is_form(&self, head: &str) -> bool {
        self.as_list()
            .and_then(|l| l.first())
            .and_then(Sexpr::as_atom)
            == Some(head)
    }
}

fn atom(input: &mut Input<'_>) -> PResult<Sexpr> {
    take_while(1.., |c: char| {
        !c.is_whitespace() && c != '(' && c != ')' && c != '"'
    })
    .map(|s: &str| Sexpr::Atom(s.to_string()))
    .parse_next(input)
}

/// One backslash escape inside a quoted string, decoded.
fn escape(input: &mut Input<'_>) -> PResult<String> {
    preceded('\\', any)
        .map(|c: char| match c {
            'n' => "\n".to_string(),
            't' => "\t".to_string(),
            '"' => "\"".to_string(),
            '\\' => "\\".to_string(),
            other => format!("\\{other}"),
        })
        .parse_next(input)
}

fn plain_run(input: &mut Input<'_>) -> PResult<String> {
    take_till(1.., ['"', '\\'])
        .map(str::to_string)
        .parse_next(input)
}

fn string(input: &mut Input<'_>) -> PResult<Sexpr> {
    delimited(
        '"',
        repeat(0.., alt((escape, plain_run))).fold(String::new, |mut acc, piece: String| {
            acc.push_str(&piece);
            acc
        }),
        '"',
    )
    .map(Sexpr::Str)
    .parse_next(input)
}

fn list(input: &mut Input<'_>) -> PResult<Sexpr> {
    delimited(
        ('(', multispace0),
        repeat(0.., terminated(sexpr, multispace0)),
        ')',
    )
    .map(Sexpr::List)
    .parse_next(input)
}

fn sexpr(input: &mut Input<'_>) -> PResult<Sexpr> {
    alt((list, string, atom)).parse_next(input)
}

fn document(input: &mut Input<'_>) -> PResult<Vec<Sexpr>> {
    delimited(
        multispace0,
        repeat(0.., terminated(sexpr, multispace0)),
        multispace0,
    )
    .parse_next(input)
}

/// Parse a whole document: a whitespace-separated sequence of s-expressions.
pub fn parse_all(text: &str) -> Result<Vec<Sexpr>> {
    document
        .parse(Input::new(text))
        .map_err(|e| anyhow!("malformed s-expression at byte {}: {e}", e.offset()))
}

/// Cut the `# initial pancake program` section out of `cake --explore`
/// stdout: the text after that header line, up to the next `# ` header.
pub fn cut_initial_program(stdout: &str) -> Result<&str> {
    const HEADER: &str = "# initial pancake program";
    let Some(start) = stdout.find(HEADER) else {
        bail!("`cake --pancake --explore` output has no `{HEADER}` section");
    };
    let rest = &stdout[start + HEADER.len()..];
    let end = rest.find("\n# ").unwrap_or(rest.len());
    Ok(&rest[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured from `cake --pancake --explore` (CakeML arm8-64, job 2960).
    const EXPLORE: &str = r#"# initial pancake program

(1 func main ()
   (seq
      (annot "location" "(3:19 3:20)")
      (return (Const 0x0))))

(1 global scratch := (Const 0x0))

(1 func tally ((r : 1))
   (seq
      (seq
         (annot "location" "(9:4 9:35)")
         (annot "@" " requires 0 <= r && r < 5 "))
      (seq
         (annot "location" "(10:4 10:34)")
         (annot "@" " ensures retval == r + 1 "))
      (seq
         (annot "location" "(11:11 11:15)")
         (return (Add (Var local r) (Const 0x1))))))

# after pan_simp

(1 func main () (return (Const 0x0)))
"#;

    #[test]
    fn cuts_the_initial_section_only() {
        let section = cut_initial_program(EXPLORE).unwrap();
        assert!(section.contains("func tally"));
        assert!(!section.contains("after pan_simp"));
        assert!(cut_initial_program("nothing here").is_err());
    }

    #[test]
    fn parses_functions_globals_and_annotations() {
        let forms = parse_all(cut_initial_program(EXPLORE).unwrap()).unwrap();
        assert_eq!(forms.len(), 3);

        let main = forms[0].as_list().unwrap();
        assert_eq!(main[0].as_atom(), Some("1"));
        assert_eq!(main[1].as_atom(), Some("func"));
        assert_eq!(main[2].as_atom(), Some("main"));
        assert_eq!(main[3], Sexpr::List(vec![]));

        let global = forms[1].as_list().unwrap();
        assert_eq!(global[1].as_atom(), Some("global"));
        assert_eq!(global[2].as_atom(), Some("scratch"));
        assert_eq!(global[3].as_atom(), Some(":="));

        let tally = forms[2].as_list().unwrap();
        assert_eq!(tally[2].as_atom(), Some("tally"));
        // params: ((r : 1))
        let params = tally[3].as_list().unwrap();
        let r = params[0].as_list().unwrap();
        assert_eq!(r[0].as_atom(), Some("r"));
        assert_eq!(r[2].as_atom(), Some("1"));
        assert!(tally[4].is_form("seq"));
    }

    #[test]
    fn annotation_text_is_verbatim() {
        let forms = parse_all(r#"(annot "@" " ensures retval == (r < 5 ? 1 : 0) ")"#).unwrap();
        let annot = forms[0].as_list().unwrap();
        assert_eq!(annot[1].as_str(), Some("@"));
        assert_eq!(
            annot[2].as_str(),
            Some(" ensures retval == (r < 5 ? 1 : 0) ")
        );
    }

    #[test]
    fn decodes_string_escapes() {
        let forms = parse_all(r#"(annot "@" " requires 0 <= r &&\n     r < 10 ")"#).unwrap();
        let annot = forms[0].as_list().unwrap();
        assert_eq!(annot[2].as_str(), Some(" requires 0 <= r &&\n     r < 10 "));
        let forms = parse_all(r#"(annot "@" "a \" b \\ c\t")"#).unwrap();
        assert_eq!(
            forms[0].as_list().unwrap()[2].as_str(),
            Some("a \" b \\ c\t")
        );
    }

    #[test]
    fn rejects_unbalanced_input() {
        assert!(parse_all("(1 func main (").is_err());
        assert!(parse_all("(a) )").is_err());
    }
}

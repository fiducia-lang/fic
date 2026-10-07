//! Compiler diagnostic types for the Fiducia language.
//!
//! Provides [`Diagnostic`] (a single error or warning with source context)
//! and [`Diagnostics`] (a collection that implements [`Error`] for use with
//! `anyhow`). Renders rustc-style diagnostics via
//! [`annotate-snippets`](https://docs.rs/annotate-snippets).
//!
//! A pass collects both severities into one `Vec<Diagnostic>` as it walks;
//! at the end it drains the warnings with [`Diagnostics::warnings`] for the
//! caller to print, then decides `Ok`/`Err` on the errors with
//! [`Diagnostics::finish`].

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::ops::Range;

use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};
use winnow::error::{ContextError, ParseError};

/// How serious a diagnostic is: an error fails the check, a warning is
/// printed and the check goes on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The program is rejected.
    Error,
    /// The program is accepted; the user is told.
    Warning,
}

impl Severity {
    /// The rendered prefix, `error` or `warning`.
    fn label(self) -> &'static str {
        match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        }
    }

    /// The `annotate-snippets` level this severity renders at.
    fn level(self) -> Level<'static> {
        match self {
            Severity::Error => Level::ERROR,
            Severity::Warning => Level::WARNING,
        }
    }
}

/// A compiler diagnostic with source context for rich rendering.
///
/// Displays as a rustc-style diagnostic with the span highlighted in the
/// original source text. An error unless built with
/// [`warn_at`](Self::warn_at).
#[derive(Debug, Clone)]
pub struct Diagnostic {
    severity: Severity,
    message: String,
    span: Range<usize>,
    input: Option<String>,
    filename: Option<String>,
}

impl Diagnostic {
    /// Create an error with source text for rich snippet rendering.
    pub fn new(message: String, span: Range<usize>, input: String) -> Self {
        Self {
            severity: Severity::Error,
            message,
            span,
            input: Some(input),
            filename: None,
        }
    }

    /// Create an error without source text (for validate/typecheck).
    ///
    /// Call [`resolve_source`](Self::resolve_source) later to load source
    /// from the file for rich rendering.
    pub fn at(message: String, span: Range<usize>, filename: String) -> Self {
        Self {
            severity: Severity::Error,
            message,
            span,
            input: None,
            filename: Some(filename),
        }
    }

    /// Create a warning without source text, the counterpart of
    /// [`at`](Self::at).
    pub fn warn_at(message: String, span: Range<usize>, filename: String) -> Self {
        Self {
            severity: Severity::Warning,
            ..Self::at(message, span, filename)
        }
    }

    /// Convert a winnow `ParseError` into an error.
    pub fn from_parse(error: &ParseError<&str, ContextError>) -> Self {
        let message = error.inner().to_string();
        let input = (*error.input()).to_owned();
        let span = error.char_span();
        Self {
            severity: Severity::Error,
            message,
            span,
            input: Some(input),
            filename: None,
        }
    }

    /// Whether this is an error or a warning.
    pub fn severity(&self) -> Severity {
        self.severity
    }

    /// Attach a filename for display in the snippet origin.
    pub fn with_filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }

    /// Returns the diagnostic message.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the byte span of the error in the source.
    pub fn span(&self) -> &Range<usize> {
        &self.span
    }

    /// Returns the source text, if available.
    pub fn input(&self) -> Option<&str> {
        self.input.as_deref()
    }

    /// Returns the source filename, if set.
    pub fn filename(&self) -> Option<&str> {
        self.filename.as_deref()
    }

    /// Load source text from the file on disk for rich snippet rendering.
    pub fn resolve_source(&mut self) {
        if self.input.is_some() {
            return;
        }
        if let Some(ref filename) = self.filename {
            self.input = fs::read_to_string(filename).ok();
        }
    }
}

impl Display for Diagnostic {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let title = if self.message.is_empty() {
            "unexpected token"
        } else {
            &self.message
        };

        let label = self.severity.label();
        let Some(ref input) = self.input else {
            // No source — render title only with filename
            if let Some(ref filename) = self.filename {
                return write!(f, "{label}: {title}\n --> {filename}");
            }
            return write!(f, "{label}: {title}");
        };

        let mut snippet = Snippet::source(input)
            .fold(true)
            .annotation(AnnotationKind::Primary.span(self.span.clone()));

        if let Some(ref filename) = self.filename {
            snippet = snippet.path(filename);
        }

        let group = self.severity.level().primary_title(title).element(snippet);

        let renderer = Renderer::styled();
        let output = renderer.render(&[group]);
        write!(f, "{output}")
    }
}

impl Error for Diagnostic {}

/// A collection of compiler diagnostics.
///
/// Implements `Display` (joins all messages) and `Error`, so it can be
/// converted to `anyhow::Error` with `?`.
#[derive(Debug)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl Diagnostics {
    /// Returns `true` if there are no diagnostics.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Resolve source text for all diagnostics (loads from disk).
    pub fn resolve_sources(&mut self) {
        for d in &mut self.0 {
            d.resolve_source();
        }
    }

    /// Turn a pass's accumulated errors into its result: `Ok(value)` if
    /// `errors` is empty, else `Err` with sources resolved for rendering.
    ///
    /// Every pass follows the same shape — collect diagnostics into a
    /// `Vec` as it walks the AST, then decide `Ok`/`Err` at the end — so
    /// this replaces that boilerplate at each call site. A pass that also
    /// warns drains its warnings with [`warnings`](Self::warnings) first:
    /// everything still in `errors` fails the pass.
    pub fn finish<T>(errors: Vec<Diagnostic>, value: T) -> Result<T, Self> {
        if errors.is_empty() {
            Ok(value)
        } else {
            let mut diags = Self(errors);
            diags.resolve_sources();
            Err(diags)
        }
    }

    /// Take the warnings out of a pass's accumulated diagnostics, in
    /// order and with sources resolved, leaving the errors behind for
    /// [`finish`](Self::finish). The caller prints the result.
    pub fn warnings(diagnostics: &mut Vec<Diagnostic>) -> Self {
        let (warnings, errors) = diagnostics
            .drain(..)
            .partition(|d| d.severity == Severity::Warning);
        *diagnostics = errors;
        let mut warnings = Self(warnings);
        warnings.resolve_sources();
        warnings
    }
}

impl Display for Diagnostics {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{d}")?;
        }
        Ok(())
    }
}

impl Error for Diagnostics {}

/// Format parse-stage errors with a filename attached to each.
pub fn format_errors(errors: &[Diagnostic], filename: &str) -> String {
    errors
        .iter()
        .map(|e| e.clone().with_filename(filename).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_renders_with_its_own_label() {
        let warning = Diagnostic::warn_at("x shadows y".to_owned(), 0..1, "p.fi".to_owned());
        assert_eq!(warning.severity(), Severity::Warning);
        assert_eq!(warning.to_string(), "warning: x shadows y\n --> p.fi");

        let error = Diagnostic::at("x shadows y".to_owned(), 0..1, "p.fi".to_owned());
        assert_eq!(error.severity(), Severity::Error);
        assert_eq!(error.to_string(), "error: x shadows y\n --> p.fi");

        // With source text the snippet renderer carries the level.
        let rendered = Diagnostic::new("odd".to_owned(), 0..1, "x: int;".to_owned());
        assert!(rendered.to_string().contains("error"));
        let rendered = Diagnostic {
            severity: Severity::Warning,
            ..rendered
        };
        assert!(rendered.to_string().contains("warning"));
    }

    #[test]
    fn warnings_are_drained_and_errors_stay_in_order() {
        fn texts(ds: &[Diagnostic]) -> Vec<&str> {
            ds.iter().map(Diagnostic::message).collect()
        }
        let mut found = vec![
            Diagnostic::warn_at("w1".to_owned(), 0..1, "p.fi".to_owned()),
            Diagnostic::at("e1".to_owned(), 1..2, "p.fi".to_owned()),
            Diagnostic::warn_at("w2".to_owned(), 2..3, "p.fi".to_owned()),
            Diagnostic::at("e2".to_owned(), 3..4, "p.fi".to_owned()),
        ];
        let warnings = Diagnostics::warnings(&mut found);
        assert_eq!(texts(&warnings.0), ["w1", "w2"]);
        assert_eq!(texts(&found), ["e1", "e2"]);
        assert!(Diagnostics::finish(found, ()).is_err());

        // Nothing but warnings: the pass succeeds.
        let mut only = vec![Diagnostic::warn_at("w".to_owned(), 0..1, "p.fi".to_owned())];
        let warnings = Diagnostics::warnings(&mut only);
        assert_eq!(warnings.0.len(), 1);
        assert!(Diagnostics::finish(only, ()).is_ok());
    }
}

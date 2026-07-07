//! Compiler diagnostic types for the Fiducia language.
//!
//! Provides [`Diagnostic`] (a single error with source context) and [`Diagnostics`]
//! (a collection that implements [`Error`] for use with `anyhow`).
//! Renders rustc-style diagnostics via [`annotate-snippets`](https://docs.rs/annotate-snippets).

use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::ops::Range;

use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};
use winnow::error::{ContextError, ParseError};

/// A compiler diagnostic with source context for rich rendering.
///
/// Displays as a rustc-style diagnostic with the error span highlighted
/// in the original source text.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    message: String,
    span: Range<usize>,
    input: Option<String>,
    filename: Option<String>,
}

impl Diagnostic {
    /// Create a `Diagnostic` with source text for rich snippet rendering.
    pub fn new(message: String, span: Range<usize>, input: String) -> Self {
        Self {
            message,
            span,
            input: Some(input),
            filename: None,
        }
    }

    /// Create a `Diagnostic` without source text (for validate/typecheck).
    ///
    /// Call [`resolve_source`](Self::resolve_source) later to load source
    /// from the file for rich rendering.
    pub fn at(message: String, span: Range<usize>, filename: String) -> Self {
        Self {
            message,
            span,
            input: None,
            filename: Some(filename),
        }
    }

    /// Convert a winnow `ParseError` into a `Diagnostic`.
    pub fn from_parse(error: &ParseError<&str, ContextError>) -> Self {
        let message = error.inner().to_string();
        let input = (*error.input()).to_owned();
        let span = error.char_span();
        Self {
            message,
            span,
            input: Some(input),
            filename: None,
        }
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

        let Some(ref input) = self.input else {
            // No source — render title only with filename
            if let Some(ref filename) = self.filename {
                return write!(f, "error: {title}\n --> {filename}");
            }
            return write!(f, "error: {title}");
        };

        let mut snippet = Snippet::source(input)
            .fold(true)
            .annotation(AnnotationKind::Primary.span(self.span.clone()));

        if let Some(ref filename) = self.filename {
            snippet = snippet.path(filename);
        }

        let group = Level::ERROR.primary_title(title).element(snippet);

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
    /// this replaces that boilerplate at each call site.
    pub fn finish<T>(errors: Vec<Diagnostic>, value: T) -> Result<T, Self> {
        if errors.is_empty() {
            Ok(value)
        } else {
            let mut diags = Self(errors);
            diags.resolve_sources();
            Err(diags)
        }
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

//! Compiler diagnostic types for the Fiducia language.
//!
//! Provides [`Diagnostic`] (a single error with source context) and [`Diagnostics`]
//! (a collection that implements [`std::error::Error`] for use with `anyhow`).
//! Renders rustc-style diagnostics via [`annotate-snippets`](https://docs.rs/annotate-snippets).

use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};
use winnow::error::ContextError;

/// A compiler diagnostic with source context for rich rendering.
///
/// Displays as a rustc-style diagnostic with the error span highlighted
/// in the original source text.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    message: String,
    span: std::ops::Range<usize>,
    input: Option<String>,
    filename: Option<String>,
}

impl Diagnostic {
    /// Create a `Diagnostic` with source text for rich snippet rendering.
    pub fn new(message: String, span: std::ops::Range<usize>, input: String) -> Self {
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
    pub fn at(message: String, span: std::ops::Range<usize>, filename: String) -> Self {
        Self {
            message,
            span,
            input: None,
            filename: Some(filename),
        }
    }

    /// Convert a winnow `ParseError` into a `Diagnostic`.
    pub fn from_parse(error: &winnow::error::ParseError<&str, ContextError>) -> Self {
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

    /// Load source text from the file on disk for rich snippet rendering.
    pub fn resolve_source(&mut self) {
        if self.input.is_some() {
            return;
        }
        if let Some(ref filename) = self.filename {
            self.input = std::fs::read_to_string(filename).ok();
        }
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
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

impl std::error::Error for Diagnostic {}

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

    /// Return `Ok(())` if empty, otherwise resolve sources and return `Err(self)`.
    pub fn into_result(mut self) -> Result<(), Self> {
        if self.0.is_empty() {
            return Ok(());
        }
        for d in &mut self.0 {
            d.resolve_source();
        }
        Err(self)
    }
}

impl std::fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, d) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            write!(f, "{d}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostics {}

/// Format parse-stage errors with a filename attached to each.
pub fn format_errors(errors: &[Diagnostic], filename: &str) -> String {
    errors
        .iter()
        .map(|e| e.clone().with_filename(filename).to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

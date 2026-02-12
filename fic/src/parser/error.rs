//! Error types for Fiducia parser diagnostics.
//!
//! Converts winnow parse errors into [`annotate-snippets`](https://docs.rs/annotate-snippets)
//! rendered diagnostics with source context and highlighted spans.

use annotate_snippets::{AnnotationKind, Level, Renderer, Snippet};
use winnow::error::ContextError;

/// A parse error with source context for rich rendering.
///
/// Displays as a rustc-style diagnostic with the error span highlighted
/// in the original source text.
#[derive(Debug, Clone)]
pub struct ParseError {
    message: String,
    span: std::ops::Range<usize>,
    input: Option<String>,
    filename: Option<String>,
}

impl ParseError {
    /// Create a `ParseError` with source text for rich snippet rendering.
    pub fn new(message: String, span: std::ops::Range<usize>, input: String) -> Self {
        Self {
            message,
            span,
            input: Some(input),
            filename: None,
        }
    }

    /// Create a `ParseError` without source text (for validate/typecheck).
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

    /// Convert a winnow `ParseError` into a diagnostic `ParseError`.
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

impl std::fmt::Display for ParseError {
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

impl std::error::Error for ParseError {}

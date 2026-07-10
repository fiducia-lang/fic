//! Language server for the Fiducia language.
//!
//! Provides real-time diagnostics (parse, validate, typecheck errors) via
//! the Language Server Protocol over stdio. On any file change, the server
//! re-runs the full project pipeline and publishes diagnostics for all files.
//!
//! Ships as a standalone `fic-lsp` binary (analogous to `rust-analyzer` vs
//! `rustc`) that depends on the `fic` crate as a library, so the default
//! compiler binary stays free of the async/LSP dependency stack.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use dashmap::DashMap;
use tower_lsp::jsonrpc;
use tower_lsp::lsp_types::{
    DiagnosticSeverity, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, DidSaveTextDocumentParams, Hover, HoverContents, HoverParams,
    HoverProviderCapability, InitializeParams, InitializeResult, InitializedParams, MarkedString,
    MessageType, Position, Range, SemanticTokensFullOptions, SemanticTokensOptions,
    SemanticTokensParams, SemanticTokensResult, SemanticTokensServerCapabilities,
    ServerCapabilities, TextDocumentSyncCapability, TextDocumentSyncKind, Url,
};
use tower_lsp::{Client, LanguageServer, LspService, Server};

use fic::ast::{PdProgram, System};
use fic::error::{Diagnostic, Diagnostics};
use fic::parser::{parse_program, parse_system};
use fic::pass::{resolve, typecheck};

mod hover;
mod semantic_tokens;
mod tokenize;

type LspDiagnostic = tower_lsp::lsp_types::Diagnostic;

struct Backend {
    client: Client,
    documents: DashMap<Url, String>,
}

/// Convert a byte offset in source text to an LSP `Position` (0-based line and column).
#[allow(clippy::cast_possible_truncation)]
fn byte_offset_to_position(source: &str, offset: usize) -> Position {
    let offset = offset.min(source.len());
    let before = &source[..offset];
    let line = before.matches('\n').count() as u32;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let col = (offset - line_start) as u32;
    Position::new(line, col)
}

/// Convert an LSP `Position` (0-based line and column) to a byte offset in source text.
fn position_to_byte_offset(source: &str, position: Position) -> usize {
    let mut offset = 0;
    for (i, line) in source.split('\n').enumerate() {
        #[allow(clippy::cast_possible_truncation)]
        if i as u32 == position.line {
            #[allow(clippy::cast_possible_truncation)]
            return offset + (position.character as usize).min(line.len());
        }
        offset += line.len() + 1;
    }
    source.len()
}

/// Convert a compiler [`Diagnostic`] to an LSP diagnostic using the given source text.
fn diagnostic_to_lsp(diag: &Diagnostic, source: &str) -> LspDiagnostic {
    let range = Range::new(
        byte_offset_to_position(source, diag.span().start),
        byte_offset_to_position(source, diag.span().end),
    );
    LspDiagnostic {
        range,
        severity: Some(DiagnosticSeverity::ERROR),
        source: Some("fic".into()),
        message: diag.message().to_string(),
        ..Default::default()
    }
}

/// Discover the single `.fis` file and all `.fi` files in a directory.
fn discover_files(dir: &Path) -> Option<(PathBuf, Vec<PathBuf>)> {
    let entries = fs::read_dir(dir).ok()?;
    let mut fis_files = Vec::new();
    let mut fi_files = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        match path.extension().and_then(|e| e.to_str()) {
            Some("fis") => fis_files.push(path),
            Some("fi") => fi_files.push(path),
            _ => {}
        }
    }

    if fis_files.len() != 1 {
        return None;
    }

    fi_files.sort();
    Some((fis_files.remove(0), fi_files))
}

/// Collect pipeline diagnostics (from validate/typecheck) into per-file LSP diagnostics.
fn collect_diagnostics(
    diagnostics: &Diagnostics,
    uri_map: &HashMap<String, Url>,
    source_map: &HashMap<String, String>,
    file_diagnostics: &mut HashMap<Url, Vec<LspDiagnostic>>,
) {
    for diag in &diagnostics.0 {
        if let Some(filename) = diag.filename() {
            if let (Some(uri), Some(src)) = (uri_map.get(filename), source_map.get(filename)) {
                file_diagnostics
                    .entry(uri.clone())
                    .or_default()
                    .push(diagnostic_to_lsp(diag, src));
            }
        }
    }
}

impl Backend {
    /// Get source text for a file: from open documents first, then disk.
    fn get_source(&self, path: &Path) -> Option<String> {
        let uri = Url::from_file_path(path).ok()?;
        if let Some(entry) = self.documents.get(&uri) {
            return Some(entry.value().clone());
        }
        fs::read_to_string(path).ok()
    }

    /// Parse every file in a project directory, ignoring diagnostics —
    /// used by hover, which only needs a best-effort AST to resolve against.
    fn parse_project(&self, project_dir: &Path) -> Option<(System, Vec<PdProgram>)> {
        let (fis_path, fi_paths) = discover_files(project_dir)?;

        let fis_source = self.get_source(&fis_path)?;
        let mut system = parse_system(&fis_source).ok()?;
        system.filename = fis_path.display().to_string();

        let mut programs = Vec::new();
        for fi_path in &fi_paths {
            let Some(fi_source) = self.get_source(fi_path) else {
                continue;
            };
            let Ok(mut program) = parse_program(&fi_source) else {
                continue;
            };
            program.filename = fi_path.display().to_string();
            let pd_name = fi_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();
            programs.push(PdProgram { pd_name, program });
        }

        Some((system, programs))
    }

    /// Run the full pipeline and publish diagnostics for all project files.
    async fn on_change(&self, uri: &Url) {
        let Ok(file_path) = uri.to_file_path() else {
            return;
        };
        let Some(project_dir) = file_path.parent() else {
            return;
        };
        let Some((fis_path, fi_paths)) = discover_files(project_dir) else {
            return;
        };

        let mut uri_map: HashMap<String, Url> = HashMap::new();
        let mut source_map: HashMap<String, String> = HashMap::new();
        let mut file_diagnostics: HashMap<Url, Vec<LspDiagnostic>> = HashMap::new();

        // Parse .fis file
        let Ok(fis_uri) = Url::from_file_path(&fis_path) else {
            return;
        };
        let fis_filename = fis_path.display().to_string();
        let Some(fis_source) = self.get_source(&fis_path) else {
            return;
        };

        uri_map.insert(fis_filename.clone(), fis_uri.clone());
        source_map.insert(fis_filename.clone(), fis_source.clone());
        file_diagnostics.insert(fis_uri.clone(), Vec::new());

        let system = match parse_system(&fis_source) {
            Ok(mut sys) => {
                sys.filename = fis_filename;
                Some(sys)
            }
            Err(errors) => {
                let lsp_errors = errors
                    .iter()
                    .map(|e| diagnostic_to_lsp(e, &fis_source))
                    .collect();
                file_diagnostics.insert(fis_uri.clone(), lsp_errors);
                None
            }
        };

        // Parse .fi files
        let mut programs = Vec::new();
        for fi_path in &fi_paths {
            let Ok(fi_uri) = Url::from_file_path(fi_path) else {
                continue;
            };
            let fi_filename = fi_path.display().to_string();
            let Some(fi_source) = self.get_source(fi_path) else {
                continue;
            };

            let pd_name = fi_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string();

            uri_map.insert(fi_filename.clone(), fi_uri.clone());
            source_map.insert(fi_filename.clone(), fi_source.clone());
            file_diagnostics.entry(fi_uri.clone()).or_default();

            match parse_program(&fi_source) {
                Ok(mut program) => {
                    program.filename = fi_filename;
                    programs.push(PdProgram { pd_name, program });
                }
                Err(errors) => {
                    let lsp_errors = errors
                        .iter()
                        .map(|e| diagnostic_to_lsp(e, &fi_source))
                        .collect();
                    file_diagnostics.insert(fi_uri, lsp_errors);
                }
            }
        }

        // Run resolution + typecheck if system parsed successfully
        if let Some(ref system) = system {
            if let Err(ref diags) = resolve(system, &programs) {
                collect_diagnostics(diags, &uri_map, &source_map, &mut file_diagnostics);
            }
            if let Err(ref diags) = typecheck(system, &programs) {
                collect_diagnostics(diags, &uri_map, &source_map, &mut file_diagnostics);
            }
        }

        // Publish diagnostics for all project files (clears stale errors)
        for (file_uri, diags) in file_diagnostics {
            self.client.publish_diagnostics(file_uri, diags, None).await;
        }
    }
}

#[tower_lsp::async_trait]
impl LanguageServer for Backend {
    async fn initialize(&self, _: InitializeParams) -> jsonrpc::Result<InitializeResult> {
        Ok(InitializeResult {
            capabilities: ServerCapabilities {
                text_document_sync: Some(TextDocumentSyncCapability::Kind(
                    TextDocumentSyncKind::FULL,
                )),
                semantic_tokens_provider: Some(
                    SemanticTokensServerCapabilities::SemanticTokensOptions(
                        SemanticTokensOptions {
                            legend: semantic_tokens::legend(),
                            full: Some(SemanticTokensFullOptions::Bool(true)),
                            ..Default::default()
                        },
                    ),
                ),
                hover_provider: Some(HoverProviderCapability::Simple(true)),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    async fn initialized(&self, _: InitializedParams) {
        self.client
            .log_message(MessageType::INFO, "fic language server initialized")
            .await;
    }

    async fn shutdown(&self) -> jsonrpc::Result<()> {
        Ok(())
    }

    async fn did_open(&self, params: DidOpenTextDocumentParams) {
        let uri = params.text_document.uri.clone();
        self.documents
            .insert(uri.clone(), params.text_document.text);
        self.on_change(&uri).await;
    }

    async fn did_change(&self, params: DidChangeTextDocumentParams) {
        let uri = params.text_document.uri.clone();
        if let Some(change) = params.content_changes.into_iter().last() {
            self.documents.insert(uri.clone(), change.text);
        }
        self.on_change(&uri).await;
    }

    async fn did_save(&self, params: DidSaveTextDocumentParams) {
        self.on_change(&params.text_document.uri).await;
    }

    async fn did_close(&self, params: DidCloseTextDocumentParams) {
        self.documents.remove(&params.text_document.uri);
    }

    async fn semantic_tokens_full(
        &self,
        params: SemanticTokensParams,
    ) -> jsonrpc::Result<Option<SemanticTokensResult>> {
        let Ok(path) = params.text_document.uri.to_file_path() else {
            return Ok(None);
        };
        let Some(source) = self.get_source(&path) else {
            return Ok(None);
        };
        let data = semantic_tokens::semantic_tokens(&source);
        Ok(Some(SemanticTokensResult::Tokens(
            tower_lsp::lsp_types::SemanticTokens {
                result_id: None,
                data,
            },
        )))
    }

    async fn hover(&self, params: HoverParams) -> jsonrpc::Result<Option<Hover>> {
        let uri = params.text_document_position_params.text_document.uri;
        let Ok(file_path) = uri.to_file_path() else {
            return Ok(None);
        };
        let Some(project_dir) = file_path.parent() else {
            return Ok(None);
        };
        let Some((system, programs)) = self.parse_project(project_dir) else {
            return Ok(None);
        };
        let Some(source) = self.get_source(&file_path) else {
            return Ok(None);
        };

        let filename = file_path.display().to_string();
        let offset =
            position_to_byte_offset(&source, params.text_document_position_params.position);

        let Some(text) = hover::hover_at(&system, &programs, &filename, offset) else {
            return Ok(None);
        };

        Ok(Some(Hover {
            contents: HoverContents::Scalar(MarkedString::String(text)),
            range: None,
        }))
    }
}

/// Run the LSP server on stdin/stdout.
#[tokio::main]
async fn main() {
    let stdin = tokio::io::stdin();
    let stdout = tokio::io::stdout();
    let (service, socket) = LspService::new(|client| Backend {
        client,
        documents: DashMap::new(),
    });
    Server::new(stdin, stdout, socket).serve(service).await;
}

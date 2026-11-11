//! `fire.toml` schema and deserialisation.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ProjectConfig {
    pub project: ProjectSection,
    pub run: RunSection,
    pub verify: Option<VerifySection>,
}

/// `[project]`.
#[derive(Debug, Deserialize)]
pub struct ProjectSection {
    pub name: String,
    pub src: String,
    /// Directories searched for the headers the imported C includes, after
    /// the project's own; `$NAME` reads the environment, a relative path is
    /// the project directory's.
    #[serde(default)]
    pub include: Vec<String>,
}

/// `[run]`.
#[derive(Debug, Deserialize)]
pub struct RunSection {
    /// `qemu` or `hardware`.
    pub mode: String,
    /// `{img}` is substituted with the absolute image path.
    #[serde(default)]
    pub args: Vec<String>,
    pub target: TargetSection,
}

/// `[run.target]`.
#[derive(Debug, Deserialize)]
pub struct TargetSection {
    pub board: String,
    /// `debug` or `release`.
    pub profile: String,
    /// Falls back to `$MICROKIT_SDK`.
    pub sdk: Option<String>,
    /// Falls back to `$GCC`.
    pub gcc: Option<String>,
    /// Falls back to `$LD`.
    pub ld: Option<String>,
    #[serde(default)]
    pub allow_wf2_cycles: bool,
}

/// `[verify]`. Holds no keys of its own.
#[derive(Debug, Deserialize)]
pub struct VerifySection {
    pub model_checker: ModelCheckerSection,
    #[serde(default)]
    pub code_verifier: Vec<CodeVerifierSection>,
}

/// `[verify.model_checker]`.
#[derive(Debug, Deserialize)]
pub struct ModelCheckerSection {
    /// `verifyta` (future: `spin`, `prism`, …).
    pub mode: String,
    /// Falls back to `$VERIFYTA` / PATH.
    pub path: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
}

/// `[[verify.code_verifier]]`, one per foreign language.
#[derive(Debug, Deserialize)]
pub struct CodeVerifierSection {
    /// `"pnk"` today.
    pub language: String,
    /// Falls back to `$PANCAKE2VIPER` / PATH.
    pub path: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    /// Functions the verifier does not prove: their contracts are assumed,
    /// and the report says so. C only.
    #[serde(default)]
    pub assume: Vec<String>,
}

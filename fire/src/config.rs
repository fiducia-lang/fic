//! `fire.toml` schema and deserialisation.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ProjectConfig {
    pub project: ProjectSection,
    pub run: RunSection,
    pub verify: Option<VerifySection>,
}

/// `[project]` — project identity and source location.
#[derive(Debug, Deserialize)]
pub struct ProjectSection {
    /// Short name used for the output image / model filename stem.
    pub name: String,
    /// Directory containing `.fis`/`.fi` files, relative to `fire.toml`.
    pub src: String,
}

/// `[run]` — execution mode and arguments for `fire run`.
///
/// Example:
/// ```toml
/// [run]
/// mode = "qemu"
/// args = [
///     "-machine", "virt,virtualization=on",
///     "-cpu",     "cortex-a53",
///     "-device",  "loader,file={img},addr=0x70000000,cpu-num=0",
/// ]
///
/// [run.target]
/// board   = "qemu_virt_aarch64"
/// profile = "debug"
/// ```
#[derive(Debug, Deserialize)]
pub struct RunSection {
    /// Execution mode: `qemu` or `hardware`.
    pub mode: String,
    /// Arguments passed verbatim to the executor (e.g. `qemu-system-aarch64`).
    /// The placeholder `{img}` is substituted with the absolute image path.
    #[serde(default)]
    pub args: Vec<String>,
    /// `[run.target]` — hardware target and build toolchain.
    pub target: TargetSection,
}

/// `[run.target]` — hardware target and build toolchain for `fire run`.
#[derive(Debug, Deserialize)]
pub struct TargetSection {
    /// Microkit board identifier (e.g. `qemu_virt_aarch64`, `kria_k26`).
    pub board: String,
    /// Build profile: `debug` or `release`.
    pub profile: String,
    /// Path to the Microkit SDK root. Optional — falls back to `$MICROKIT_SDK`.
    pub sdk: Option<String>,
    /// AArch64 cross-compiler binary. Optional — falls back to `$GCC`.
    pub gcc: Option<String>,
    /// AArch64 cross-linker binary. Optional — falls back to `$LD`.
    pub ld: Option<String>,
    /// Pass `--allow-wf2-cycles` to `fic`: skip the structural WF2
    /// acyclicity check. Use when deadlock-freedom is established by
    /// `fire verify` instead (WF2 rejects cyclic topologies even when
    /// they are deadlock-free under a fair scheduler).
    #[serde(default)]
    pub allow_wf2_cycles: bool,
}

/// `[verify]` — formal verification configuration for `fire verify`.
/// Holds no keys of its own; it's the parent of `[verify.model_checker]` and
/// `[[verify.code_verifier]]`, mirroring the `ModelChecker`/`CodeVerifier`
/// split `fire`'s own `verify` module makes internally.
///
/// Example:
/// ```toml
/// [verify.model_checker]
/// mode = "verifyta"
/// path = "/opt/uppaal/verifyta"  # optional
/// args = []                      # optional extra flags
///
/// [[verify.code_verifier]]       # optional — only if the project has .pnk imports
/// language = "pancake"
/// path = "/opt/bin/pancake2viper"
/// args = []
/// ```
///
/// A custom query file is a per-invocation input, not project
/// configuration — pass it on the command line: `fire verify -q <FILE>`.
#[derive(Debug, Deserialize)]
pub struct VerifySection {
    /// `[verify.model_checker]` — the model checker that checks the model's
    /// own design-level properties (verifyta today).
    pub model_checker: ModelCheckerSection,
    /// `[[verify.code_verifier]]` — one entry per foreign language with a
    /// code verifier configured, each proving the contracts the model
    /// assumes for that language's imports. Empty for a project with none.
    #[serde(default)]
    pub code_verifier: Vec<CodeVerifierSection>,
}

/// `[verify.model_checker]` — the model checker `fire verify` runs against
/// the emitted model.
#[derive(Debug, Deserialize)]
pub struct ModelCheckerSection {
    /// Verification engine: `verifyta` (future: `spin`, `prism`, …).
    pub mode: String,
    /// Path to the model checker binary. Optional — falls back to
    /// `$VERIFYTA` / PATH.
    pub path: Option<String>,
    /// Extra flags passed to the model checker after the model and query
    /// arguments.
    #[serde(default)]
    pub args: Vec<String>,
}

/// `[[verify.code_verifier]]` — one code verifier per foreign language,
/// mirroring `[verify.model_checker]`'s own `path`/`args` shape. Today's one
/// producer is `pancake2viper` (Viper/Silicon) for Pancake; the shape is
/// tool-agnostic on purpose, since Rust (Prusti) and C (VST) are later
/// producers of the same effect language, each its own array entry.
#[derive(Debug, Deserialize)]
pub struct CodeVerifierSection {
    /// Foreign language this verifier proves contracts for (`"pancake"`
    /// today).
    pub language: String,
    /// Path to the code verifier binary. Optional — falls back to
    /// `$PANCAKE2VIPER` / PATH.
    pub path: Option<String>,
    /// Extra flags passed to the code verifier after its own arguments.
    #[serde(default)]
    pub args: Vec<String>,
}

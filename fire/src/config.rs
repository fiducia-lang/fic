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
    /// The `CakeML` compiler (`cake`) that compiles `.pnk` imports. Optional —
    /// falls back to `$CAKE_ML`, then `cake` on PATH. Passed to `fic` as
    /// `CAKE_ML` for `build`, `run` and `verify`.
    pub cake: Option<String>,
}

/// `[verify]` — formal verification configuration for `fire verify`.
///
/// Example:
/// ```toml
/// [verify]
/// mode = "verifyta"
/// path = "/opt/uppaal/verifyta"          # optional
/// args = []                              # optional extra flags
/// pancake2viper = "/opt/bin/pancake2viper" # optional, for .pnk imports
/// ```
///
/// A custom query file is a per-invocation input, not project
/// configuration — pass it on the command line: `fire verify -q <FILE>`.
#[derive(Debug, Deserialize)]
pub struct VerifySection {
    /// Verification engine: `verifyta` (future: `spin`, `prism`, …).
    pub mode: String,
    /// Path to the verifier binary. Optional — falls back to `$VERIFYTA` / PATH.
    pub path: Option<String>,
    /// Extra flags passed to the verifier after the model and query arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// The `pancake2viper` binary that proves the contracts of `.pnk`
    /// imports before verifyta checks the model that assumes them.
    /// Optional — falls back to `$PANCAKE2VIPER`, then PATH. Required (not
    /// skipped) whenever the project imports Pancake.
    pub pancake2viper: Option<String>,
    /// A Viper shared-memory model (`-m`) for `pancake2viper`, relative to
    /// `project.src`: the `load_<region>` / `store_<region>` contracts that
    /// give meaning to the Pancake code's `!ldw` / `!stw` on mapped regions
    /// (declared in the `.pnk` with `/@ shared … @/`). Without it the
    /// transpiler rejects any shared-memory access.
    pub pancake_model: Option<String>,
}

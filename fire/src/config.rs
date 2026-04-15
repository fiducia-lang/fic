//! `project.toml` schema and deserialisation.

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct ProjectConfig {
    pub project: ProjectSection,
    pub target: TargetSection,
    pub run: RunSection,
    pub qemu: Option<QemuSection>,
}

/// `[project]` — project identity and source location.
#[derive(Debug, Deserialize)]
pub struct ProjectSection {
    /// Short name used for the output image filename.
    pub name: String,
    /// Directory containing `.fis`/`.fi` files, relative to `project.toml`.
    pub src: String,
}

/// `[target]` — board and build profile.
#[derive(Debug, Deserialize)]
pub struct TargetSection {
    /// Microkit board identifier (e.g. `qemu_virt_aarch64`, `kria_k26`).
    pub board: String,
    /// Build profile: `debug` or `release`.
    pub profile: String,
}

/// `[run]` — how to execute the built image.
#[derive(Debug, Deserialize)]
pub struct RunSection {
    /// Execution mode: `qemu` or `hardware`.
    pub mode: String,
}

/// `[qemu]` — QEMU invocation arguments.
///
/// Each string in `args` is passed directly to `qemu-system-aarch64`.
/// The placeholder `{img}` is substituted with the absolute path to the
/// built `.img` file at runtime.
///
/// Example:
/// ```toml
/// [qemu]
/// args = [
///     "-machine", "virt,virtualization=on",
///     "-cpu",     "cortex-a53",
///     "-device",  "loader,file={img},addr=0x70000000,cpu-num=0",
/// ]
/// ```
#[derive(Debug, Deserialize)]
pub struct QemuSection {
    pub args: Vec<String>,
}

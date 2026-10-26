//! A `.h` import's paired `.c`: the driver source compiled beside the
//! unit, and scanned with the header.

use std::path::{Path, PathBuf};

/// Top-level directory names conventionally used to hold public headers,
/// paired with a sibling `src/` directory holding the matching `.c`.
const HEADER_DIR_NAMES: &[&str] = &["include", "header", "headers", "c", "inc"];

/// Resolve a `.h` import path to its paired `.c` source path.
///
/// Tries, in order, and takes the first candidate that exists on disk
/// under `input`:
/// - Flat: the `.c` is a sibling of the `.h` (`eth.h` → `eth.c`).
/// - `header/` subfolder: a `.h` living in a directory named `header` pairs
///   with the `.c` in that directory's parent (`c/header/eth.h` → `c/eth.c`).
/// - Nested `src/`: a `.h`'s own directory has a `src/` subdirectory holding
///   the `.c` (`c/eth.h` → `c/src/eth.c`) — headers and sources share one
///   top-level folder, split by a nested `src/`.
/// - `<headerdir>/` + `src/` split: a `.h` whose *top-level* directory is a
///   conventional header-dir name pairs with the `.c` in a sibling `src/`
///   at the project root (`include/eth.h` → `src/eth.c`) — the
///   common-C-practice split of interface from implementation.
///
/// Falls back to the flat sibling if none of the above exist, so a genuine
/// missing-file error still names the path the user actually wrote.
pub(crate) fn source_for_header(input: &Path, header_path: &Path) -> PathBuf {
    let sibling = header_path.with_extension("c");
    if input.join(&sibling).exists() {
        return sibling;
    }

    if let Some(parent) = header_path.parent() {
        if parent.file_name() == Some(std::ffi::OsStr::new("header")) {
            let sibling_dir = parent.parent().unwrap_or_else(|| Path::new(""));
            let stem = header_path.file_stem().unwrap_or_default();
            let candidate = sibling_dir.join(stem).with_extension("c");
            if input.join(&candidate).exists() {
                return candidate;
            }
        }

        let stem = header_path.file_stem().unwrap_or_default();
        let nested = parent.join("src").join(stem).with_extension("c");
        if input.join(&nested).exists() {
            return nested;
        }
    }

    let mut components: Vec<_> = header_path.components().collect();
    if let Some(std::path::Component::Normal(top)) = components.first() {
        if HEADER_DIR_NAMES.contains(&top.to_string_lossy().as_ref()) {
            components[0] = std::path::Component::Normal(std::ffi::OsStr::new("src"));
            let candidate: PathBuf = components.iter().collect::<PathBuf>().with_extension("c");
            if input.join(&candidate).exists() {
                return candidate;
            }
        }
    }

    sibling
}

# Fiducia Compiler - Installation Guide

## Quick Install

### Prerequisites

You need Rust installed. If you don't have it:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env  # Add cargo to PATH
```

### Install the Compiler

```bash
cd <path to fiducia compiler>/rust
cargo install --path .
```

This installs `fic` to `~/.cargo/bin/fic` (should be in your PATH automatically).

### Verify Installation

```bash
fic --version
# Should output: fic 0.3.0
```

### Quick Test

```bash
# Create a simple test file
cat > hello.fis << 'EOF'
Low MemoryRegion mr1 = new MemoryRegion(1, 0x200000);
ProtectionDomain pd1 = new ProtectionDomain(100);
System = pd1;
EOF

# Compile it
fic hello.fis

# Generate XML
fic hello.fis --emit=sdf -o hello.system
```

## Distribution Package

### Binary Location

After building, the optimized binary is at:
```
<path to fiducia compiler>/rust/target/release/fic
```

You can distribute this binary directly to other systems with the same architecture.

### Creating a Distribution Package

```bash
# Build release version
cd <path to fiducia compiler>/rust
cargo build --release

# Create a distribution directory
mkdir -p dist/fic-0.3.0
cp target/release/fic dist/fic-0.3.0/
cp README.md dist/fic-0.3.0/
cp INSTALL.md dist/fic-0.3.0/

# Create tarball
cd dist
tar -czf fic-0.3.0-macos-aarch64.tar.gz fic-0.3.0/
```

### Installing from Binary Distribution

```bash
# Extract the package
tar -xzf fic-0.3.0-macos-aarch64.tar.gz
cd fic-0.3.0

# Copy to a directory in PATH
sudo cp fic /usr/local/bin/
# OR for user-only install:
cp fic ~/.cargo/bin/

# Verify
fic --version
```

## Uninstall

### If Installed via Cargo

```bash
cargo uninstall fic
```

### If Installed Manually

```bash
# Find the binary location
which fic

# Remove it
rm $(which fic)
# OR
sudo rm /usr/local/bin/fic
```

## Updating

### From Source

```bash
cd <path to fiducia compiler>/rust
git pull  # If using version control
cargo install --path . --force
```

The `--force` flag will overwrite the existing installation.

## Platform-Specific Notes

### macOS (Apple Silicon)

The binary is built for `aarch64-apple-darwin` architecture. It works natively on M1/M2/M3 Macs.

### macOS (Intel)

If building on Intel Mac, the binary will be for `x86_64-apple-darwin`.

### Linux

Cross-compilation is possible but requires additional setup. For native Linux builds:

```bash
cargo build --release --target x86_64-unknown-linux-gnu
```

### Windows

Not currently supported, but WSL2 works perfectly:

```bash
# In WSL2 Ubuntu/Debian
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cd /path/to/fiducia-lang/rust
cargo install --path .
```

## Troubleshooting

### `fic` command not found after install

Add `~/.cargo/bin` to your PATH:

```bash
# Add to ~/.bashrc or ~/.zshrc
export PATH="$HOME/.cargo/bin:$PATH"

# Then reload
source ~/.bashrc  # or source ~/.zshrc
```

### Permission denied when running `fic`

```bash
chmod +x ~/.cargo/bin/fic
```

### Old version still showing after update

```bash
# Clear cargo cache and reinstall
cargo uninstall fic
cargo clean
cargo install --path .
```

### Build fails with dependency errors

```bash
# Update Rust toolchain
rustup update

# Clean and rebuild
cargo clean
cargo build --release
```

## Getting Help

```bash
# Show help manual
fic
# or
fic --help
```

For issues and bug reports, see the project repository.

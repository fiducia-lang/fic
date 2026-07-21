# Model Checker Cheat Sheet

## Spin

### Installation from source

From the repository root:

```bash
cd <path-to-spin-repo>/Spin
make
```

If you want the standard system install and have permission:

```bash
sudo make install
```

On macOS, if you do not want to use sudo, install into your user-local prefix instead:

```bash
mkdir -p "$HOME/.local/bin" "$HOME/.local/share/man/man1"
make install DESTDIR="$HOME/.local"
```

Make sure the binary is on your PATH:

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc
source ~/.zshrc
```

Verify the installation:

```bash
spin -V
```

Expected output:

```text
Spin Version 6.5.2 -- 18 September 2025
```

### Usage instructions

Spin reads a Promela model file and can generate and compile a verifier:

```bash
spin model.pml
```

To compile the generated C verifier:

```bash
gcc -O2 -o pan pan.c
```

To run the verifier:

```bash
./pan
```

Common workflow:

```bash
spin -a model.pml
gcc -O2 -o pan pan.c
./pan
```

For help:

```bash
spin -H
```

### Exhaustive verification with a depth limit

For each PROMELA model file `mymodel.pml`, use the following sequence of shell
commands to build and run a binary from command line verifying the absence of
assertion failures or deadlocks in the model by exhaustive search:

```bash
spin -a mymodel.pml # produces pan.c
gcc -o mybinary pan.c # produces verification binary
./mybinary -m10000000 # runs with specified max depth 10000000
```

Spin's default depth limit of 10000 (used if no `-m` argument is given) may
not be enough to verify a given model by exhaustive search - if you see an
`error: max search depth too small` followed by depths that repeatedly cap out
at the (specified depth limit - 1) then the search will not be exhaustive, in
which case you'll need to try again with an increased depth limit.

## UPPAAL

### Installation

See [Installation — UPPAAL (for `fire verify`)](../../manual/src/installation.md#uppaal-for-fire-verify).

### Running the GUI

```sh
uppaal echo_server_signalling.xml &
```

Three tabs along the top:

- **Editor.** Browse the five templates by clicking their names in the
  left sidebar (`Client`, `Copy`, `TxVirt`, `RxVirt`, `Driver`).
  Locations and edges are laid out by hand; you can drag them.
- **Simulator.** Step the system one transition at a time. The
  "Process" pane shows each PD's current location; the "Variables"
  pane shows every channel buffer counter and signal flag. Pick an
  enabled transition from the bottom panel to fire it. Useful for
  sanity-checking a trace: does an RX arrival drain through the
  pipeline to a TX send?
- **Verifier.** Holds the queries embedded in the XML's `<queries>`
  block. Click each "Check" button.

### Running on the command line

```sh
cd uppaal/
verifyta -q echo_server_signalling.xml
```

Useful flags:

| Flag                  | What it does                                                   |
|-----------------------|------------------------------------------------------------------|
| `-q`                  | quiet — only print Q answers, not progress                     |
| `-t0` / `-t1` / `-t2` | trace level: shortest / fastest / no trace (default: -t2)      |
| `-s`                  | print verification statistics (states explored, time, memory)  |
| `-u`                  | print summary of unique state space                             |
| `-o0`                 | depth-first search (default `-o1` is breadth-first)            |
| `-S0` / `-S1` / `-S2` | state-space reduction: none / conservative / aggressive        |
| `-X`                  | exhaustive even when a counter-example is found                 |

For quick iteration:
```sh
verifyta -s -t0 echo_server_signalling.xml
```

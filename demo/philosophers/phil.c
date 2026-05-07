// Stub implementation of the `phil.c` external module imported by
// phil0.fi … phil5.fi.
//
// The dining-philosophers demo exercises Fiducia's process algebra; the
// activities `think` and `eat` are placeholders — replace with whatever
// you'd like the philosophers to actually do.  The Fiducia-side
// `Phil()` process runs the synchronisation; this file only owns the
// effects.

#include <microkit.h>
#include <stdint.h>

// Channel ids — patched by the Microkit loader from the .fis
// declarations.  Names must match the Chan declarations in
// philosophers.fis exactly.
uint64_t p0_left;
uint64_t p0_right;
uint64_t p0_seat;

void think(void) {
  // Placeholder for "thinking" — e.g. busy-loop, sleep, or print.
  microkit_dbg_puts("phil: think\n");
}

void eat(void) {
  // Placeholder for "eating" — same shape as `think`.
  microkit_dbg_puts("phil: eat\n");
}

// Microkit lifecycle hooks — empty bodies are fine.  The real action
// is driven by Fiducia's process scheduling.
void init(void) {}

void notified(microkit_channel ch) {
  // The Fiducia process expression decides what to do on each
  // notification; this stub just ignores them.
  (void)ch;
}

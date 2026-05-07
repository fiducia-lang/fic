// Stub implementation of the `fork.c` external module imported by
// fork0.fi … fork5.fi.
//
// In CSP the fork has no internal state — it just synchronises with
// whichever philosopher is currently holding it.  The Fiducia process
// expression captures all of that; this file only provides the
// Microkit lifecycle hooks.

#include <microkit.h>
#include <stdint.h>

// Channel ids referenced from this fork's two adjacent philosophers.
// Patched by the Microkit loader.
uint64_t left_chan;
uint64_t right_chan;

void init(void) {}

void notified(microkit_channel ch) {
  // The Fiducia Fork() process drives the choice between the two
  // adjacent philosophers; nothing to do at the C level.
  (void)ch;
}

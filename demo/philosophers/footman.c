// Stub implementation of the `footman.c` external module imported by
// footman.fi.
//
// The footman maintains a seated counter and exposes two events,
// `admit` and `excuse`, that the Fiducia-side process invokes.  The
// `seats_available` boolean is the guard the process expression
// pattern-matches on; we flip it whenever the seated count crosses
// the N-1 threshold.

#include <microkit.h>
#include <stdint.h>
#include <stdbool.h>

// Patched by the Microkit loader from the .fi/`Mapping` and the
// constructor block.  (None right now — the demo doesn't yet declare
// any mappings; this file is purely state-bearing.)

// Maximum seated philosophers the footman admits at once.  N-1 with N=6.
#define MAX_SEATED 5

static int seated = 0;

// Fiducia-side global.  The Fiducia process reads `[seats_available]`
// in its guard.
bool seats_available = true;

void admit(void) {
  if (seated < MAX_SEATED) {
    seated += 1;
    if (seated == MAX_SEATED) {
      seats_available = false;
    }
  }
}

void excuse(void) {
  if (seated > 0) {
    seated -= 1;
    seats_available = true;
  }
}

void init(void) {}

void notified(microkit_channel ch) {
  // The Fiducia Foot() process drives the admit / excuse loop;
  // nothing to do at the C level.
  (void)ch;
}

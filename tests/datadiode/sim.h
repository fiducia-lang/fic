/* Traffic generator for the datadiode fixture (QEMU stand-in for a real
 * NIC peer feeding eth_outer). Narrow helpers only — no init()/notified().
 */
#ifndef SIM_H
#define SIM_H

#include <stdint.h>

/* One-shot: craft a burst of synthetic frames into eth_outer's receive
 * ring and signal it (s2o2 emulates the NIC interrupt path, s2o the
 * shared-memory input path). */
void sim_gen(void);

#endif /* SIM_H */

/* Probe glue for the virtio-net spike: bring the device up, then echo
 * every received frame back out. No init()/notified() here — the
 * generated PD unit owns the entry points.
 */
#ifndef PROBE_DRV_H
#define PROBE_DRV_H

/* Scan the virtio-mmio window, log what's found, init the first net
 * device against the DMA region. */
void probe_setup(void);

/* Ack the IRQ, drain RX, echo each frame back (TX). */
void probe_poll(void);

#endif /* PROBE_DRV_H */

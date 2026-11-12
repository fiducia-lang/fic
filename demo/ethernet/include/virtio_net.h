/* Minimal virtio-net driver over the virtio-mmio modern (v2) transport:
 * raw ethernet frames, no offloads.
 *
 * Adapted from sDDF's virtio network driver (github.com/au-ts/sddf,
 * BSD-2-Clause) and the OASIS VIRTIO 1.2 virtqueue layouts (BSD-3-Clause).
 */
#ifndef VIRTIO_NET_H
#define VIRTIO_NET_H

#include <stdbool.h>
#include <stdint.h>

/* Queue size for both RX and TX rings (power of two, <= QueueNumMax). */
#define VIRTIO_NET_QUEUE_SIZE 128
/* Per-frame buffer: 12-byte virtio-net header + frame, 2 KiB stride. */
#define VIRTIO_NET_BUF_SIZE 2048
/* Longest frame: a buffer less its virtio-net header. */
#define VIRTIO_NET_FRAME_MAX (VIRTIO_NET_BUF_SIZE - 12)

/* Number of virtio-mmio slots in one 4 KiB window page (0x200 stride). */
#define VIRTIO_MMIO_SLOTS_PER_PAGE 8

/* These contracts are assumed, not proved: the driver reaches the device
 * through raw addresses and `volatile` rings, which WP does not model. A
 * caller's proof uses them as given. `assigns` lists only what a caller can
 * name; it leaves out the driver's own state and the device's. */

/* Bring up the `nth` virtio-net device (counting from slot 0) in the
 * window page at `window_vaddr`, with its virtqueues in
 * [dma_vaddr, +2 MiB), uncached and physically contiguous, seen by the
 * device at dma_paddr.
 * Returns the slot index (0..7), negative on failure. */
/*@ assigns \nothing; */
int virtio_net_up(uintptr_t window_vaddr, unsigned nth, uintptr_t dma_vaddr, uintptr_t dma_paddr);

/* Pop one received frame, without its virtio-net header, into `dst`
 * (>= VIRTIO_NET_BUF_SIZE). `*len` is at most VIRTIO_NET_FRAME_MAX, whatever
 * the device reports. False if nothing pending or the frame is empty. */
/*@ requires \valid(dst + (0 .. VIRTIO_NET_BUF_SIZE - 1)) && \valid(len);
    assigns dst[0 .. VIRTIO_NET_BUF_SIZE - 1], *len;
    ensures *len <= VIRTIO_NET_FRAME_MAX; */
bool virtio_net_rx(uint8_t *dst, uint16_t *len);

/* Queue one frame for transmission; `frame` is copied, its first
 * VIRTIO_NET_FRAME_MAX bytes if `len` is more. */
/*@ requires \valid_read(frame + (0 .. len - 1));
    assigns \nothing; */
void virtio_net_tx(const uint8_t *frame, uint16_t len);

/* Read and acknowledge the device's interrupt status. */
/*@ assigns \nothing; */
uint32_t virtio_net_ack(void);

#endif /* VIRTIO_NET_H */

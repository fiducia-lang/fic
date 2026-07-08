/* Minimal virtio-net driver over the virtio-mmio modern (v2) transport,
 * for QEMU's `virt` machine — raw ethernet frames only, no offloads.
 *
 * Self-contained adaptation of sDDF's virtio network driver
 * (github.com/au-ts/sddf, drivers/network/virtio + include/sddf/virtio,
 * BSD-2-Clause) and the OASIS VIRTIO 1.2 virtqueue layouts
 * (BSD-3-Clause); trimmed to a single translation unit with a
 * copy-in/copy-out API so it slots behind the datadiode fixture's
 * narrow driver helpers (#239, data-diode#4).
 */
#ifndef VIRTIO_NET_H
#define VIRTIO_NET_H

#include <stdbool.h>
#include <stdint.h>

/* Queue size for both RX and TX rings (power of two, <= QueueNumMax). */
#define VIRTIO_NET_QUEUE_SIZE 128
/* Per-frame buffer: 12-byte virtio-net header + frame, 2 KiB stride. */
#define VIRTIO_NET_BUF_SIZE 2048

/* DMA area the driver needs inside an uncached, physically-contiguous
 * region: rings + buffers for both queues. 2 MiB is ample. */
#define VIRTIO_NET_DMA_SIZE (2 * 1024 * 1024)

/* Scan the virtio-mmio window (32 slots x 0x200 at 0xa000000 on qemu
 * virt) for the n-th network device; returns the slot index or -1. */
int virtio_net_scan(uintptr_t window_vaddr, unsigned nth);

/* Bring the device at `regs_vaddr` up: reset, negotiate VERSION_1,
 * build the RX/TX virtqueues inside [dma_vaddr, +VIRTIO_NET_DMA_SIZE)
 * (device sees it at dma_paddr), pre-post all RX buffers, DRIVER_OK.
 * Returns 0 on success, negative on any handshake failure. */
int virtio_net_init(uintptr_t regs_vaddr, uintptr_t dma_vaddr, uintptr_t dma_paddr);

/* Pop one received frame into `dst` (>= VIRTIO_NET_BUF_SIZE), strip the
 * virtio-net header, re-post the buffer. False if nothing pending. */
bool virtio_net_rx(uint8_t *dst, uint16_t *len);

/* Queue one frame for transmission (copied out of `frame`). */
void virtio_net_tx(const uint8_t *frame, uint16_t len);

/* Read-and-acknowledge the device's interrupt status. */
uint32_t virtio_net_ack(void);

#endif /* VIRTIO_NET_H */

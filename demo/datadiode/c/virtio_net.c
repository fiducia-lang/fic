#include "header/virtio_net.h"

#include <microkit.h>

/* ── virtio-mmio register block (VIRTIO 1.2 §4.2.2; from sDDF) ───────── */

#define VIRTIO_MMIO_MAGIC 0x74726976u
#define VIRTIO_DEVICE_ID_NET 1

typedef volatile struct {
    uint32_t MagicValue;
    uint32_t Version;
    uint32_t DeviceID;
    uint32_t VendorID;
    uint32_t DeviceFeatures;
    uint32_t DeviceFeaturesSel;
    uint32_t _reserved0[2];
    uint32_t DriverFeatures;
    uint32_t DriverFeaturesSel;
    uint32_t _reserved1[2];
    uint32_t QueueSel;
    uint32_t QueueNumMax;
    uint32_t QueueNum;
    uint32_t _reserved2[2];
    uint32_t QueueReady;
    uint32_t _reserved3[2];
    uint32_t QueueNotify;
    uint32_t _reserved4[3];
    uint32_t InterruptStatus;
    uint32_t InterruptACK;
    uint32_t _reserved5[2];
    uint32_t Status;
    uint32_t _reserved6[3];
    uint32_t QueueDescLow;
    uint32_t QueueDescHigh;
    uint32_t _reserved7[2];
    uint32_t QueueDriverLow;
    uint32_t QueueDriverHigh;
    uint32_t _reserved8[2];
    uint32_t QueueDeviceLow;
    uint32_t QueueDeviceHigh;
    uint32_t _reserved9[21];
    uint32_t ConfigGeneration;
    uint32_t Config[];
} virtio_mmio_regs_t;

#define STATUS_ACKNOWLEDGE 0x1
#define STATUS_DRIVER 0x2
#define STATUS_DRIVER_OK 0x4
#define STATUS_FEATURES_OK 0x8
#define STATUS_FAILED 0x80

#define VIRTIO_F_VERSION_1 32

/* ── virtqueue layouts (OASIS VIRTIO 1.2) ────────────────────────────── */

#define VIRTQ_DESC_F_WRITE 2

struct virtq_desc {
    uint64_t addr;
    uint32_t len;
    uint16_t flags;
    uint16_t next;
};

struct virtq_avail {
    uint16_t flags;
    uint16_t idx;
    uint16_t ring[];
};

struct virtq_used_elem {
    uint32_t id;
    uint32_t len;
};

struct virtq_used {
    uint16_t flags;
    uint16_t idx;
    struct virtq_used_elem ring[];
};

/* 12-byte header preceding every frame under VIRTIO_F_VERSION_1. */
struct virtio_net_hdr {
    uint8_t flags;
    uint8_t gso_type;
    uint16_t hdr_len;
    uint16_t gso_size;
    uint16_t csum_start;
    uint16_t csum_offset;
    uint16_t num_buffers;
};

#define NET_HDR_LEN ((uint32_t)sizeof(struct virtio_net_hdr))

/* ── driver state ────────────────────────────────────────────────────── */

#define Q VIRTIO_NET_QUEUE_SIZE

struct vq {
    volatile struct virtq_desc *desc;
    volatile struct virtq_avail *avail;
    volatile struct virtq_used *used;
    volatile uint8_t *bufs; /* Q x VIRTIO_NET_BUF_SIZE */
    uint64_t bufs_paddr;
    uint16_t last_used;
};

static virtio_mmio_regs_t *regs;
static struct vq rxq;
static struct vq txq;
static uint16_t tx_next;

static inline void barrier(void)
{
    __sync_synchronize();
}

static int scan(uintptr_t window_vaddr, unsigned nth)
{
    unsigned seen = 0;
    for (int slot = 0; slot < VIRTIO_MMIO_SLOTS_PER_PAGE; slot++) {
        virtio_mmio_regs_t *r = (virtio_mmio_regs_t *)(window_vaddr + 0x200u * slot);
        if (r->MagicValue == VIRTIO_MMIO_MAGIC && r->DeviceID == VIRTIO_DEVICE_ID_NET) {
            if (seen == nth) {
                return slot;
            }
            seen++;
        }
    }
    return -1;
}

/* Carve one queue's rings + buffers out of the DMA area at `off`,
 * returning the offset past it. All ring pointers are 4 KiB aligned —
 * stricter than the spec asks, simpler to reason about. */
static uintptr_t vq_carve(struct vq *q, uintptr_t dma_vaddr, uintptr_t dma_paddr, uintptr_t off)
{
    uintptr_t desc_off = off;
    uintptr_t avail_off = desc_off + 0x1000;
    uintptr_t used_off = avail_off + 0x1000;
    uintptr_t bufs_off = used_off + 0x1000;

    q->desc = (volatile struct virtq_desc *)(dma_vaddr + desc_off);
    q->avail = (volatile struct virtq_avail *)(dma_vaddr + avail_off);
    q->used = (volatile struct virtq_used *)(dma_vaddr + used_off);
    q->bufs = (volatile uint8_t *)(dma_vaddr + bufs_off);
    q->bufs_paddr = dma_paddr + bufs_off;
    q->last_used = 0;

    for (unsigned i = 0; i < Q; i++) {
        q->desc[i].addr = q->bufs_paddr + (uint64_t)i * VIRTIO_NET_BUF_SIZE;
        q->desc[i].len = VIRTIO_NET_BUF_SIZE;
        q->desc[i].flags = 0;
        q->desc[i].next = 0;
    }
    q->avail->flags = 0;
    q->avail->idx = 0;
    q->used->flags = 0;

    return bufs_off + (uintptr_t)Q * VIRTIO_NET_BUF_SIZE;
}

/* Program one virtqueue's addresses into the transport. */
static void vq_install(unsigned sel, const struct vq *q, uintptr_t dma_vaddr, uintptr_t dma_paddr)
{
    uint64_t desc = (uintptr_t)q->desc - dma_vaddr + dma_paddr;
    uint64_t avail = (uintptr_t)q->avail - dma_vaddr + dma_paddr;
    uint64_t used = (uintptr_t)q->used - dma_vaddr + dma_paddr;

    regs->QueueSel = sel;
    if (regs->QueueNumMax < Q) {
        return; /* init() checks QueueReady afterwards */
    }
    regs->QueueNum = Q;
    regs->QueueDescLow = (uint32_t)desc;
    regs->QueueDescHigh = (uint32_t)(desc >> 32);
    regs->QueueDriverLow = (uint32_t)avail;
    regs->QueueDriverHigh = (uint32_t)(avail >> 32);
    regs->QueueDeviceLow = (uint32_t)used;
    regs->QueueDeviceHigh = (uint32_t)(used >> 32);
    barrier();
    regs->QueueReady = 1;
}

static int virtio_net_init(uintptr_t regs_vaddr, uintptr_t dma_vaddr, uintptr_t dma_paddr)
{
    regs = (virtio_mmio_regs_t *)regs_vaddr;

    if (regs->MagicValue != VIRTIO_MMIO_MAGIC) {
        return -1;
    }
    if (regs->Version != 2) {
        return -2; /* legacy transport: launch QEMU with force-legacy=false */
    }
    if (regs->DeviceID != VIRTIO_DEVICE_ID_NET) {
        return -3;
    }

    /* Reset, then acknowledge (VIRTIO 1.2 §3.1.1 driver requirements). */
    regs->Status = 0;
    regs->Status = STATUS_ACKNOWLEDGE;
    regs->Status = STATUS_ACKNOWLEDGE | STATUS_DRIVER;

    /* Feature negotiation: VERSION_1 only — no offloads, raw frames. */
    regs->DriverFeaturesSel = 0;
    regs->DriverFeatures = 0;
    regs->DriverFeaturesSel = 1;
    regs->DriverFeatures = 1u << (VIRTIO_F_VERSION_1 - 32);
    regs->Status = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK;
    if (!(regs->Status & STATUS_FEATURES_OK)) {
        regs->Status = STATUS_FAILED;
        return -4;
    }

    uintptr_t off = vq_carve(&rxq, dma_vaddr, dma_paddr, 0);
    (void)vq_carve(&txq, dma_vaddr, dma_paddr, off);
    tx_next = 0;

    vq_install(0, &rxq, dma_vaddr, dma_paddr);
    vq_install(1, &txq, dma_vaddr, dma_paddr);
    regs->QueueSel = 0;
    if (!regs->QueueReady) {
        regs->Status = STATUS_FAILED;
        return -5;
    }

    /* Pre-post every RX buffer as device-writable. */
    for (unsigned i = 0; i < Q; i++) {
        rxq.desc[i].flags = VIRTQ_DESC_F_WRITE;
        rxq.avail->ring[i] = (uint16_t)i;
    }
    barrier();
    rxq.avail->idx = Q;
    barrier();

    regs->Status = STATUS_ACKNOWLEDGE | STATUS_DRIVER | STATUS_FEATURES_OK | STATUS_DRIVER_OK;
    regs->QueueNotify = 0; /* kick RX so the device sees the buffers */
    return 0;
}

int virtio_net_up(uintptr_t window_vaddr, unsigned nth, uintptr_t dma_vaddr, uintptr_t dma_paddr)
{
    int slot = scan(window_vaddr, nth);
    if (slot < 0) {
        return -100;
    }
    int rc = virtio_net_init(window_vaddr + 0x200u * (unsigned)slot, dma_vaddr, dma_paddr);
    return rc == 0 ? slot : rc;
}

bool virtio_net_rx(uint8_t *dst, uint16_t *len)
{
    barrier();
    if (rxq.last_used == rxq.used->idx) {
        return false;
    }
    volatile struct virtq_used_elem *e = &rxq.used->ring[rxq.last_used % Q];
    uint16_t id = (uint16_t)e->id;
    uint32_t total = e->len;

    uint16_t frame_len = 0;
    if (total > NET_HDR_LEN) {
        frame_len = (uint16_t)(total - NET_HDR_LEN);
        volatile const uint8_t *src = rxq.bufs + (uint32_t)id * VIRTIO_NET_BUF_SIZE + NET_HDR_LEN;
        for (uint16_t i = 0; i < frame_len; i++) {
            dst[i] = src[i];
        }
    }
    *len = frame_len;
    rxq.last_used++;

    /* Re-post the buffer. */
    rxq.avail->ring[rxq.avail->idx % Q] = id;
    barrier();
    rxq.avail->idx++;
    barrier();
    regs->QueueNotify = 0;
    return frame_len != 0;
}

void virtio_net_tx(const uint8_t *frame, uint16_t len)
{
    uint16_t id = tx_next % Q;
    tx_next++;

    volatile uint8_t *buf = txq.bufs + (uint32_t)id * VIRTIO_NET_BUF_SIZE;
    for (unsigned i = 0; i < NET_HDR_LEN; i++) {
        buf[i] = 0; /* no offloads: zeroed virtio-net header */
    }
    for (uint16_t i = 0; i < len; i++) {
        buf[NET_HDR_LEN + i] = frame[i];
    }
    txq.desc[id].len = NET_HDR_LEN + len;
    txq.desc[id].flags = 0;

    txq.avail->ring[txq.avail->idx % Q] = id;
    barrier();
    txq.avail->idx++;
    barrier();
    regs->QueueNotify = 1;
}

uint32_t virtio_net_ack(void)
{
    uint32_t status = regs->InterruptStatus;
    regs->InterruptACK = status;
    return status;
}

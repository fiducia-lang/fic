//! Conformance tests validating that the Fiducia-generated `echo_server` SDF matches
//! the canonical sDDF `echo_server` topology.
//!
//! Reference: <https://github.com/au-ts/sddf/tree/main/examples/echo_server>
//!
//! The sDDF `echo_server` uses `meta.py` + JSON config to generate its SDF dynamically;
//! there is no checked-in static .system file. This test validates the structural
//! properties of the Fiducia-generated SDF against the known sDDF topology for the
//! 2-client single-core configuration.
//!
//! Topology summary:
//!   Hardware → driver (IRQ 79) → `virt_rx` → copy0 → client0
//!                                          → copy1 → client1
//!   client0 → copy0 → `virt_tx` → driver → Hardware (TX)
//!   client1 → copy1 → `virt_tx` ↗
//!
//! # sDDF vs Fiducia differences (all intentional — Fiducia is a faithful encoding):
//!   - None found. PD names, priorities, memory region sizes, page sizes, virtual
//!     addresses, permissions, caching flags, channel topology, and IRQ number all
//!     match the sDDF reference exactly.

use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

// ── helpers ──────────────────────────────────────────────────────────────────

/// Run `fic <dir> --emit=ir -o <tmp>` and return the XML text.
fn generate_sdf(demo_dir: &Path) -> String {
    let bin = env!("CARGO_BIN_EXE_fic");
    let out = std::env::temp_dir().join("echo_server_conformance.system");

    let status = Command::new(bin)
        .args([
            demo_dir.to_str().unwrap(),
            "--emit",
            "ir",
            "-o",
            out.to_str().unwrap(),
        ])
        .status()
        .expect("Failed to spawn fic");

    assert!(status.success(), "fic --emit=ir failed");
    assert!(out.exists(), "fic did not create output file");

    let xml = std::fs::read_to_string(&out).expect("Failed to read output SDF");
    let _ = std::fs::remove_file(&out);
    xml
}

// ── XML parsing helpers ───────────────────────────────────────────────────────

/// Parsed representation of a `<protection_domain>` element (shallow — no child parsing
/// for `program_image`; we do capture maps and irqs via a second pass).
#[derive(Debug)]
struct Pd {
    name: String,
    priority: u32,
    budget: Option<u32>,
    period: Option<u32>,
    /// (`mr_name` → (vaddr, perms, cached))
    maps: HashMap<String, (u64, String, bool)>,
    /// irq number → channel id
    irqs: Vec<(u32, u32)>,
}

#[derive(Debug)]
struct Channel {
    ends: [(String, u32); 2], // [(pd_name, id); 2]
}

#[derive(Debug)]
struct MemoryRegion {
    name: String,
    size: u64,
    page_size: Option<u64>,
    phys_addr: Option<u64>,
}

/// Parse a hex or decimal attribute string into u64.
fn parse_num(s: &str) -> u64 {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("bad hex: {s}"))
    } else {
        s.parse::<u64>().unwrap_or_else(|_| panic!("bad num: {s}"))
    }
}

/// Parse the SDF XML into structured data.
#[allow(clippy::too_many_lines)]
fn parse_sdf(xml: &str) -> (Vec<MemoryRegion>, Vec<Pd>, Vec<Channel>) {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut memory_regions: Vec<MemoryRegion> = Vec::new();
    let mut pds: Vec<Pd> = Vec::new();
    let mut channels: Vec<Channel> = Vec::new();

    // State machine
    let mut current_pd: Option<Pd> = None;
    let mut current_channel_ends: Vec<(String, u32)> = Vec::new();
    let mut in_channel = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) => {
                let tag = std::str::from_utf8(e.name().as_ref()).unwrap().to_string();

                match tag.as_str() {
                    "memory_region" => {
                        let mut name = String::new();
                        let mut size = 0u64;
                        let mut page_size = None;
                        let mut phys_addr = None;
                        for attr in e.attributes().flatten() {
                            let k = std::str::from_utf8(attr.key.as_ref()).unwrap();
                            let v = attr.unescape_value().unwrap().to_string();
                            match k {
                                "name" => name = v,
                                "size" => size = parse_num(&v),
                                "page_size" => page_size = Some(parse_num(&v)),
                                "phys_addr" => phys_addr = Some(parse_num(&v)),
                                _ => {}
                            }
                        }
                        memory_regions.push(MemoryRegion {
                            name,
                            size,
                            page_size,
                            phys_addr,
                        });
                    }

                    "protection_domain" => {
                        let mut name = String::new();
                        let mut priority = 0u32;
                        let mut budget = None;
                        let mut period = None;
                        for attr in e.attributes().flatten() {
                            let k = std::str::from_utf8(attr.key.as_ref()).unwrap();
                            let v = attr.unescape_value().unwrap().to_string();
                            match k {
                                "name" => name = v,
                                "priority" => priority = v.parse().unwrap(),
                                "budget" => budget = Some(v.parse::<u32>().unwrap()),
                                "period" => period = Some(v.parse::<u32>().unwrap()),
                                _ => {}
                            }
                        }
                        current_pd = Some(Pd {
                            name,
                            priority,
                            budget,
                            period,
                            maps: HashMap::new(),
                            irqs: Vec::new(),
                        });
                    }

                    "map" => {
                        if let Some(ref mut pd) = current_pd {
                            let mut mr = String::new();
                            let mut vaddr = 0u64;
                            let mut perms = String::new();
                            let mut cached = false;
                            for attr in e.attributes().flatten() {
                                let k = std::str::from_utf8(attr.key.as_ref()).unwrap();
                                let v = attr.unescape_value().unwrap().to_string();
                                match k {
                                    "mr" => mr = v,
                                    "vaddr" => vaddr = parse_num(&v),
                                    "perms" => perms = v,
                                    "cached" => cached = v == "true",
                                    _ => {}
                                }
                            }
                            pd.maps.insert(mr, (vaddr, perms, cached));
                        }
                    }

                    "irq" => {
                        if let Some(ref mut pd) = current_pd {
                            let mut irq = 0u32;
                            let mut id = 0u32;
                            for attr in e.attributes().flatten() {
                                let k = std::str::from_utf8(attr.key.as_ref()).unwrap();
                                let v = attr.unescape_value().unwrap().to_string();
                                match k {
                                    "irq" => irq = v.parse().unwrap(),
                                    "id" => id = v.parse().unwrap(),
                                    _ => {}
                                }
                            }
                            pd.irqs.push((irq, id));
                        }
                    }

                    "channel" => {
                        in_channel = true;
                        current_channel_ends.clear();
                    }

                    "end" => {
                        if in_channel {
                            let mut pd_name = String::new();
                            let mut id = 0u32;
                            for attr in e.attributes().flatten() {
                                let k = std::str::from_utf8(attr.key.as_ref()).unwrap();
                                let v = attr.unescape_value().unwrap().to_string();
                                match k {
                                    "pd" => pd_name = v,
                                    "id" => id = v.parse().unwrap(),
                                    _ => {}
                                }
                            }
                            current_channel_ends.push((pd_name, id));
                        }
                    }

                    _ => {}
                }
            }

            Ok(Event::End(e)) => {
                let name_bytes = e.name();
                let tag = std::str::from_utf8(name_bytes.as_ref()).unwrap();
                match tag {
                    "protection_domain" => {
                        if let Some(pd) = current_pd.take() {
                            pds.push(pd);
                        }
                    }
                    "channel" => {
                        if in_channel && current_channel_ends.len() == 2 {
                            let ends = [
                                current_channel_ends[0].clone(),
                                current_channel_ends[1].clone(),
                            ];
                            channels.push(Channel { ends });
                        }
                        in_channel = false;
                        current_channel_ends.clear();
                    }
                    _ => {}
                }
            }

            Ok(Event::Eof) => break,
            Err(e) => panic!("XML parse error: {e}"),
            _ => {}
        }
    }

    (memory_regions, pds, channels)
}

// ── helpers for test assertions ───────────────────────────────────────────────

fn pd_by_name<'a>(pds: &'a [Pd], name: &str) -> &'a Pd {
    pds.iter()
        .find(|p| p.name == name)
        .unwrap_or_else(|| panic!("PD '{name}' not found in generated SDF"))
}

fn mr_by_name<'a>(mrs: &'a [MemoryRegion], name: &str) -> &'a MemoryRegion {
    mrs.iter()
        .find(|m| m.name == name)
        .unwrap_or_else(|| panic!("MemoryRegion '{name}' not found in generated SDF"))
}

/// Check that a channel connecting `pd_a` ↔ `pd_b` exists (order-insensitive).
fn assert_channel_exists(channels: &[Channel], pd_a: &str, pd_b: &str) {
    let found = channels.iter().any(|ch| {
        let names: HashSet<&str> = ch.ends.iter().map(|(n, _)| n.as_str()).collect();
        names.contains(pd_a) && names.contains(pd_b)
    });
    assert!(
        found,
        "Expected channel between '{pd_a}' and '{pd_b}' not found"
    );
}

/// Assert that `pd` has a mapping of `mr` at `vaddr` with `perms` and `cached`.
fn assert_map(pd: &Pd, mr: &str, vaddr: u64, perms: &str, cached: bool) {
    let (actual_vaddr, actual_perms, actual_cached) = pd
        .maps
        .get(mr)
        .unwrap_or_else(|| panic!("PD '{}' has no mapping for '{mr}'", pd.name));
    assert_eq!(
        *actual_vaddr, vaddr,
        "PD '{}' maps '{mr}' at wrong vaddr: expected 0x{vaddr:x}, got 0x{actual_vaddr:x}",
        pd.name
    );
    assert_eq!(
        actual_perms, perms,
        "PD '{}' maps '{mr}' with wrong perms: expected '{perms}', got '{actual_perms}'",
        pd.name
    );
    assert_eq!(
        *actual_cached, cached,
        "PD '{}' maps '{mr}' with wrong cached flag: expected {cached}, got {actual_cached}",
        pd.name
    );
}

// ── conformance test ─────────────────────────────────────────────────────────

/// Conformance test: Fiducia-generated `echo_server` SDF matches the sDDF reference topology.
///
/// Reference: <https://github.com/au-ts/sddf/tree/main/examples/echo_server>
/// (single-core, 2-client configuration)
#[test]
#[allow(clippy::too_many_lines)]
fn test_echo_server_sdf_conforms_to_sddf() {
    let demo_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("demo/echo_server");
    let xml = generate_sdf(&demo_dir);
    let (mrs, pds, channels) = parse_sdf(&xml);

    // ── 1. Counts ─────────────────────────────────────────────────────────────
    assert_eq!(pds.len(), 7, "Expected 7 protection domains");
    assert_eq!(channels.len(), 8, "Expected 8 bidirectional channels");
    // 20 ring buffers (4 KB each) + 5 DMA pools (2 MB each) + 1 MMIO (64 KB)
    assert_eq!(mrs.len(), 26, "Expected 26 memory regions");

    // ── 2. All PD names present ────────────────────────────────────────────────
    for name in &[
        "driver", "virt_rx", "virt_tx", "copy0", "copy1", "client0", "client1",
    ] {
        pd_by_name(&pds, name);
    }

    // ── 3. PD priorities (sDDF reference) ─────────────────────────────────────
    // driver=200, virt_rx=199, virt_tx=198, copy0/copy1=97, client0/client1=98
    assert_eq!(pd_by_name(&pds, "driver").priority, 200, "driver priority");
    assert_eq!(
        pd_by_name(&pds, "virt_rx").priority,
        199,
        "virt_rx priority"
    );
    assert_eq!(
        pd_by_name(&pds, "virt_tx").priority,
        198,
        "virt_tx priority"
    );
    assert_eq!(pd_by_name(&pds, "copy0").priority, 97, "copy0 priority");
    assert_eq!(pd_by_name(&pds, "copy1").priority, 97, "copy1 priority");
    assert_eq!(pd_by_name(&pds, "client0").priority, 98, "client0 priority");
    assert_eq!(pd_by_name(&pds, "client1").priority, 98, "client1 priority");

    // ── 4. Driver scheduling budget/period (sDDF: budget=100, period=400) ─────
    let driver = pd_by_name(&pds, "driver");
    assert_eq!(driver.budget, Some(100), "driver budget");
    assert_eq!(driver.period, Some(400), "driver period");

    // ── 5. Driver IRQ = 79 ────────────────────────────────────────────────────
    assert!(
        driver.irqs.iter().any(|(irq, _)| *irq == 79),
        "driver must have IRQ 79; got: {:?}",
        driver.irqs
    );

    // ── 6. Memory region sizes ────────────────────────────────────────────────
    // Ring buffers: all 4 KB (0x1000), no explicit page_size (defaults to 4 KB)
    let ring_buffers = [
        "rx_free_drv",
        "rx_active_drv",
        "tx_free_drv",
        "tx_active_drv",
        "rx_free_copy0",
        "rx_active_copy0",
        "rx_free_copy1",
        "rx_active_copy1",
        "tx_free_copy0",
        "tx_active_copy0",
        "tx_free_copy1",
        "tx_active_copy1",
        "rx_free_client0",
        "rx_active_client0",
        "rx_free_client1",
        "rx_active_client1",
        "tx_free_client0",
        "tx_active_client0",
        "tx_free_client1",
        "tx_active_client1",
    ];
    for name in &ring_buffers {
        let mr = mr_by_name(&mrs, name);
        assert_eq!(
            mr.size, 0x1000,
            "Ring buffer '{name}' should be 4 KB (0x1000)"
        );
        assert!(
            mr.page_size.is_none() || mr.page_size == Some(0x1000),
            "Ring buffer '{name}' should use default 4 KB page size"
        );
    }

    // DMA pools: all 2 MB (0x200000) with explicit page_size=0x200000 (large pages)
    let dma_pools = [
        "shared_dma_rx_drv",
        "shared_dma_copy0",
        "shared_dma_copy1",
        "shared_dma_tx_client0",
        "shared_dma_tx_client1",
    ];
    for name in &dma_pools {
        let mr = mr_by_name(&mrs, name);
        assert_eq!(mr.size, 0x20_0000, "DMA pool '{name}' should be 2 MB");
        assert_eq!(
            mr.page_size,
            Some(0x20_0000),
            "DMA pool '{name}' must use 2 MB page size (large pages for DMA)"
        );
    }

    // MMIO region: 64 KB, physical address 0x5b040000
    let eth_mmio = mr_by_name(&mrs, "eth_mmio");
    assert_eq!(eth_mmio.size, 0x1_0000, "eth_mmio should be 64 KB");
    assert_eq!(
        eth_mmio.phys_addr,
        Some(0x5b04_0000),
        "eth_mmio phys_addr should be 0x5b040000"
    );

    // ── 7. Channel topology ───────────────────────────────────────────────────
    // RX path
    assert_channel_exists(&channels, "driver", "virt_rx");
    // TX path
    assert_channel_exists(&channels, "virt_tx", "driver");
    // RX forwarding
    assert_channel_exists(&channels, "virt_rx", "copy0");
    assert_channel_exists(&channels, "virt_rx", "copy1");
    // RX delivery to clients
    assert_channel_exists(&channels, "copy0", "client0");
    assert_channel_exists(&channels, "copy1", "client1");
    // TX submission
    assert_channel_exists(&channels, "copy0", "virt_tx");
    assert_channel_exists(&channels, "copy1", "virt_tx");

    // ── 8. Memory sharing: correct PDs share each ring buffer ─────────────────
    // driver ↔ virt_rx: share rx_free_drv and rx_active_drv at the same vaddrs
    let driver_pd = pd_by_name(&pds, "driver");
    let virt_rx_pd = pd_by_name(&pds, "virt_rx");
    let virt_tx_pd = pd_by_name(&pds, "virt_tx");
    let copy0_pd = pd_by_name(&pds, "copy0");
    let copy1_pd = pd_by_name(&pds, "copy1");
    let client0_pd = pd_by_name(&pds, "client0");
    let client1_pd = pd_by_name(&pds, "client1");

    // driver maps rx rings (rw, uncached) — matched by virt_rx
    assert_map(driver_pd, "rx_free_drv", 0x5_000_000, "rw", false);
    assert_map(driver_pd, "rx_active_drv", 0x5_001_000, "rw", false);
    assert_map(virt_rx_pd, "rx_free_drv", 0x5_000_000, "rw", false);
    assert_map(virt_rx_pd, "rx_active_drv", 0x5_001_000, "rw", false);

    // driver maps tx rings (rw, uncached) — matched by virt_tx
    assert_map(driver_pd, "tx_free_drv", 0x5_002_000, "rw", false);
    assert_map(driver_pd, "tx_active_drv", 0x5_003_000, "rw", false);
    assert_map(virt_tx_pd, "tx_free_drv", 0x5_002_000, "rw", false);
    assert_map(virt_tx_pd, "tx_active_drv", 0x5_003_000, "rw", false);

    // virt_rx ↔ copy0: rx_free_copy0, rx_active_copy0
    assert_map(virt_rx_pd, "rx_free_copy0", 0x5_004_000, "rw", false);
    assert_map(virt_rx_pd, "rx_active_copy0", 0x5_005_000, "rw", false);
    assert_map(copy0_pd, "rx_free_copy0", 0x5_004_000, "rw", false);
    assert_map(copy0_pd, "rx_active_copy0", 0x5_005_000, "rw", false);

    // virt_rx ↔ copy1: rx_free_copy1, rx_active_copy1
    assert_map(virt_rx_pd, "rx_free_copy1", 0x5_006_000, "rw", false);
    assert_map(virt_rx_pd, "rx_active_copy1", 0x5_007_000, "rw", false);
    assert_map(copy1_pd, "rx_free_copy1", 0x5_006_000, "rw", false);
    assert_map(copy1_pd, "rx_active_copy1", 0x5_007_000, "rw", false);

    // virt_tx ↔ copy0: tx_free_copy0, tx_active_copy0
    assert_map(virt_tx_pd, "tx_free_copy0", 0x5_008_000, "rw", false);
    assert_map(virt_tx_pd, "tx_active_copy0", 0x5_009_000, "rw", false);
    assert_map(copy0_pd, "tx_free_copy0", 0x5_008_000, "rw", false);
    assert_map(copy0_pd, "tx_active_copy0", 0x5_009_000, "rw", false);

    // virt_tx ↔ copy1: tx_free_copy1, tx_active_copy1
    assert_map(virt_tx_pd, "tx_free_copy1", 0x5_00a_000, "rw", false);
    assert_map(virt_tx_pd, "tx_active_copy1", 0x5_00b_000, "rw", false);
    assert_map(copy1_pd, "tx_free_copy1", 0x5_00a_000, "rw", false);
    assert_map(copy1_pd, "tx_active_copy1", 0x5_00b_000, "rw", false);

    // copy0 ↔ client0: rx and tx ring pairs
    assert_map(copy0_pd, "rx_free_client0", 0x5_00c_000, "rw", false);
    assert_map(copy0_pd, "rx_active_client0", 0x5_00d_000, "rw", false);
    assert_map(copy0_pd, "tx_free_client0", 0x5_010_000, "rw", false);
    assert_map(copy0_pd, "tx_active_client0", 0x5_011_000, "rw", false);
    assert_map(client0_pd, "rx_free_client0", 0x5_00c_000, "rw", false);
    assert_map(client0_pd, "rx_active_client0", 0x5_00d_000, "rw", false);
    assert_map(client0_pd, "tx_free_client0", 0x5_010_000, "rw", false);
    assert_map(client0_pd, "tx_active_client0", 0x5_011_000, "rw", false);

    // copy1 ↔ client1: rx and tx ring pairs
    assert_map(copy1_pd, "rx_free_client1", 0x5_00e_000, "rw", false);
    assert_map(copy1_pd, "rx_active_client1", 0x5_00f_000, "rw", false);
    assert_map(copy1_pd, "tx_free_client1", 0x5_012_000, "rw", false);
    assert_map(copy1_pd, "tx_active_client1", 0x5_013_000, "rw", false);
    assert_map(client1_pd, "rx_free_client1", 0x5_00e_000, "rw", false);
    assert_map(client1_pd, "rx_active_client1", 0x5_00f_000, "rw", false);
    assert_map(client1_pd, "tx_free_client1", 0x5_012_000, "rw", false);
    assert_map(client1_pd, "tx_active_client1", 0x5_013_000, "rw", false);

    // ── 9. DMA pool sharing and permissions ───────────────────────────────────
    // shared_dma_rx_drv: driver (rw, cached), copy0 (r, cached), copy1 (r, cached)
    assert_map(driver_pd, "shared_dma_rx_drv", 0x4_000_000, "rw", true);
    assert_map(copy0_pd, "shared_dma_rx_drv", 0x4_000_000, "r", true);
    assert_map(copy1_pd, "shared_dma_rx_drv", 0x4_000_000, "r", true);

    // shared_dma_copy0: copy0 (rw, cached), client0 (r, cached)
    assert_map(copy0_pd, "shared_dma_copy0", 0x4_200_000, "rw", true);
    assert_map(client0_pd, "shared_dma_copy0", 0x4_200_000, "r", true);

    // shared_dma_copy1: copy1 (rw, cached), client1 (r, cached)
    assert_map(copy1_pd, "shared_dma_copy1", 0x4_400_000, "rw", true);
    assert_map(client1_pd, "shared_dma_copy1", 0x4_400_000, "r", true);

    // shared_dma_tx_client0: client0 (rw, cached), copy0 (r, cached)
    assert_map(client0_pd, "shared_dma_tx_client0", 0x4_600_000, "rw", true);
    assert_map(copy0_pd, "shared_dma_tx_client0", 0x4_600_000, "r", true);

    // shared_dma_tx_client1: client1 (rw, cached), copy1 (r, cached)
    assert_map(client1_pd, "shared_dma_tx_client1", 0x4_800_000, "rw", true);
    assert_map(copy1_pd, "shared_dma_tx_client1", 0x4_800_000, "r", true);

    // ── 10. MMIO mapping: driver maps eth_mmio as rw, uncached ────────────────
    assert_map(driver_pd, "eth_mmio", 0x2_000_000, "rw", false);
}

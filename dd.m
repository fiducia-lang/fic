Low MemoryRegion eth_outer_input = new MemoryRegion(1, 0x200_000);
Low MemoryRegion eth_outer_output = new MemoryRegion(1, 0x200_000);

High MemoryRegion eth_inner_input = new MemoryRegion(1, 0x200_000);
High MemoryRegion eth_inner_output = new MemoryRegion(1, 0x200_000);

High MemoryRegion ring_buffer_inner = new MemoryRegion(1);
MemoryRegion ring_buffer_outer = new MemoryRegion(1);

High MemoryRegion packet_buffer_inner = new MemoryRegion(1, 0x200_000);
MemoryRegion packet_buffer_outer = new MemoryRegion(1, 0x200_000);

MemoryRegion eth0 = new MemoryRegion(10, ,0x5b040000); 
MemoryRegion eth1 = new MemoryRegion(10, ,0x5b050000);
MemoryRegion eth_clk = new MemoryRegion(1, ,0x5b200000);

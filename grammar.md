**Disclaimer: Use with caution, Fiducia is under active development, we will later release a language reference document in a later stage.**
# Fiducia v0.0
Version 0.0 for fiducia language design that focuses on the static feature of an application:
- Declarations: `memory region`, `protection domain` and `channels` with security levels
- Orchestration of communication: `mapped memory regions` and connected `endpoints`

## Basics
name convention such as variable (i.e., object) names `vid`
```
vid ::= ^[a-zA-Z_][a-zA-Z0-9_]*$
```

## Security Labels: Extension to SDF
```
SecLabel ::= High | Low | ""
```

## Memory specific types:
Following the definition of [seL4's page sizes](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sel4.rs#L307): 
```
Small ::= 0x1000 //4KiB
Large ::= 0x200000 //2MiB
PageSize ::= Small | Large // pagesize ::= ^\d+\s*(KiB|MiB)$
MAddress ::= ^0x[1-9a-fA-F]*000$ | ^0x[0-9a-fA-F]*[02468aceACE]00000$ // must align with the memory region's pagesize
```

## Memory Region
Following [the definition from microkit](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L100-L111)
```
typedef struct {
    page_count: u64 
    page_size: PageSize // by default: Small
    phys_addr: MAddress 
} MemoryRegion
```

**Syntax**
```
SecLabel MemoryRegion vid "=" new MemoryRegion"("MSize, ?PageSize, ?MAddress")" 
```
where if it is not labeled, it is by default `Low`.

**Examples**
```
Low MemoryRegion eth0 = new MemoryRegion(10, , 0x5b040000); //specify physical address usually for device registers

High MemoryRegion ring_buffer_inner = new MemoryRegion(1);
```

Note that,
>`pagesize` is parametric to the processor architecture underlying. `Page` is an abstraction in the capability system of seL4 (`Page Capability`) over the **Frame Object** in the hardwares (refer to Chapter 7 in [seL4 manual](https://sel4.systems/Info/Docs/seL4-manual-13.0.0.pdf) for more details.). For each architecture, there could be multiple page size supported (refer to Chapter 7.2 in [microkit manual](https://docs.sel4.systems/projects/microkit/manual/latest/microkit_user_manual.pdf) for more details.), for example, 

        AArch64: 0x1000 (4KiB) | 0x200000 (2MiB)

## Mappings to Memory Regions
### Mapping Permissions
```
Permission ::= "r" | "rw" | "rwx" | "rx" | "x"
```

### Mappings to Memory Region
[SourceCode in MicroKit](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L82-L90)
```
typedef struct {
    mr: String // name of the mapped memory region
    vaddr: MAddress // symbol in the image references to this mapping
    perm: Permission
    cached: Bool //mostly for mapped device memory
    size: MAddress// by default pagecount * pagesize from the memory region mapped to; it can be a size within than the mapped memory region; Has to align with page size
} Mapping
//assume virtual address (`vaddr`) is allocated at initialisation stage
```
Note that, compared with the SDF's definition, there is no `size` originally. We have one with the intention to implement the mapping as a fat pointer which at runtime, bound checking is enforced, though prices-and-gains needs to evaluated later.

### Syntax rules for mappings
```
SecLabel "Mapping *" vid "=" vid"."map( "&" vid, Permission, Bool)
```
The difference with the SDF definition is: we removed the customizable virtual address field and allocate it at build time. 

### Example
```
Low Mapping * ring_buffer_vaddr = eth.map(&ring_buffer_outer, "rw", false);
eth.map(eth0, "rw", false); // usually maps to device registers
```

## Protection Domain
Referencing from [protection domain definition](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L170-L194) from Microkit source code.
```
typedef struct {
    priority: u8 // 0 - 254
    img: FilePath
    budget: u64 //default 1000
    period: u64 // period >= budget
    maps: Vector<Mapping *>
    irqs: Vector<u64> // 0 - ?
    setvars: Hashmap<String, MAddress>  // We won't need this in the Fiducia way that we should use the correspoding variables to program application logic directly. We keep it for now to be consistent with SDF.
}ProtectionDomain

impl ProtectionDomain{
    void map(Mapping* mp, MemoryRegion* mr, Permission perm, ?Bool cached, ?MAddress size){
        MAddress vaddr = sys.allocateVaddr(&mp, &mr)    

        mp->mr = mr.toString();
        mp->vaddr = vaddr;
        mp->perm = perm;
        mp->caches = cached | true;
        mp->size = size | mr->page_count * mr->page_size

        maps.push(&mp)
        setvars.insert(mp.toString(), vaddr.concat(size))
    }

    void irq(u64 id){
        irqs.push(159);
    }

    void setvars(uint_ptr &var, MemoryRegion * mr, String valuetype){
        MAddress v = 
            match value with
                "vaddr" -> maps.map(|m| m.mr = mr.toString()).unwrap().vaddr
                "paddr" -> mr -> phys_addr
                "size"  -> mr->pageCount  * mr->pageSize

        setvars.insert(var.toString(), v)
    }
}
```

### Syntax
```
ProtectionDomain vid = "new" ProtectionDomain"("u8, FilePath, ?u64, ?u64 ")"
```

### Example
Refer to datadiode.fi

TODO: deal with the rest of the PD's attributes, i.e.
- passive: bool //default to false,
- stack_size: u64 // between 4KiB - 16MiB and 4K page aligned and defaults to 4KiB
- smc: bool // only on ARM, defaults to false 
- child_pds: Vector<ProtectionDomain *>
- virtual_machine: VM //Child VM
- parent: u8 // 0-62

## Channel
```
typedef Chan = u8 // 0~62
```

### Syntax
```
"Chan" vid "=" ProtectionDomain "<->" ProtectionDomain
"Sync Chan" vid "=" ProtectionDomain "-->" ProtectionDomain // The left has lower priority than the right
```

### Example
```
Chan ch1 = Eth_inner.eth <-> DataDiode.dd
```

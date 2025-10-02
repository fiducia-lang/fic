Version 0.0 for fiducia language design that focuses on the static feature of an application: 
- Declerations: `memory region`, `protection domain` and `channels` with security levels
- Orchestration of communication: `mapped memory regions` and connected `endpoints`

## Declerations
### Basics
- name conversion such as variable (i.e., object) names `vid`
```
vid ::= ^[a-zA-Z_][a-zA-Z0-9_]*$
```

### Memory specific types:
Following the definition of [seL4's page sizes](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sel4.rs#L307): 
```
Small ::= 0x1000 //4KiB
Large ::= 0x200000 //2MiB
PageSize ::= Small | Large // pagesize ::= ^\d+\s*(KiB|MiB)$
MAddress ::= ^0x[1-9a-fA-F]*000$ | ^0x[0-9a-fA-F]*[02468aceACE]00000$ // must align with the memory region's pagesize
```

### Microkit's system definition types

#### Security Labels

    Shall we extend the security label with richer information like [Jif's labeled types](https://www.cs.cornell.edu/jif/doc/jif-3.3.0/manual.html)? Which would be more fine grained.
```
SecLabel ::= High | Low | ""
```

#### Memory Region
Following [the definition from microkit](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L100-L111)
```
typedef struct {
    name: String
    page_count: u64 
    ?page_size: PageSize // by default Small
    ?phys_addr: MAddress
} MemoryRegion
```

Grammar for declaring a memory region as
```
SecLabel MemoryRegion vid "=" new MemoryRegion"("MSize, PageSize, MAddress")" 
```
where if it is not labeled, it is by default `Low`.

Examples:
```
Low MemoryRegion eth0;
eth0 = new MemoryRegion(10, , 0x5b040000);
```
or 
```
Low MemoryRegion eth0 = new MemoryRegion(10, , 0x5b040000);
```

>`pagesize` is parametric to the processor architectture underlying. `Page` is an abstraction in the capability system of seL4 (`Page Capability`) over the **Frame Object** in the hardwares (refer to Chapter 7 in [seL4 manual](https://sel4.systems/Info/Docs/seL4-manual-13.0.0.pdf) for more details.). For each architecture, there could be multiple page size supported (refer to Chapter 7.2 in [microkit manual](https://docs.sel4.systems/projects/microkit/manual/latest/microkit_user_manual.pdf) for more details.), for example, 

        AArch64: 0x1000 (4KiB) | 0x200000 (2MiB)

#### Protection Domain
Referencing from [protection domain definition](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L170-L194) from Microkit source code.

##### Mappings to Memory Regions
- Mapping Permissions
```
Permission ::= r | w | x
```

- Mappings to Memory Region
[SourceCode in MicroKit](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L82-L90)
```
typedef struct {
    base: uint_ptr // stores the physical address to the mapped memory region
    perm: Permission
    ?size: MAddress// size = pagecount * pagesize from the memory region mapped to.
    ?symbol: String
} Mapping
```

**Syntax rules for mappings**
```
SecLabel "Mapping *" vid "=" vid".map(" "&" vid, Permission, Bool")"
```
The difference with the SDF definition is: we removed the custmisable virtual address field and allocate it at build time. 

**Example**
```
Low Mapping * ring_buffer_vaddr = eth.map(&ring_buffer_outer, "rw", false);
```


```
Type ProtectionDomain{
    priority: u8 // 0 - 254
    ?budget: u64 //default 1000
    ?period: u64 // period >= budget
    ?map: Vector<Mapping>
    ?irqs: Vector<u64> // 0 - ?
    ?setvars: Vector<Mapping *> //SetVar is alias for mapped memory, multiple SetVar can point to the same mapped memory
    // program_image: FilePath // TODO: elf images could be possibly replaced by a DSL or others, to be decided.

    // ?passive: bool //default to false
    // ?stack_size: u64 // between 4KiB - 16MiBm and 4K page aligned and defaults to 4KiB
    // ?smc: bool // only on ARM, defaults to false 
    // ?child_pds: Vector<ProtectionDomain>
    // ?virtual_machine: VM //Child VM
    // parent: u8 // 0-62
}
```

## Execution - TODO.
### Initialisation Phase:
- Potential implementation logic: https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/monitor/src/main.c#L103

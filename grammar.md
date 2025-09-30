Version 0.0 for fiducia language design that focuses on the static feature of an application: 
- Declerations: `memory region`, `protection domain` and `channels` with security levels
- Orchestration of communication: `mapped memory regions` and connected `endpoints`

## Declerations
### Memory specific types:
Following the definition of [seL4's page sizes](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sel4.rs#L307): 
```
Small ::= 0x1000 //4KiB
Large ::= 0x200000 //2MiB
PageSize ::= Small | Large // pagesize ::= ^\d+\s*(KiB|MiB)$
MSize ::= ^0x[1-9a-fA-F]*000$ | ^0x[0-9a-fA-F]*[02468aceACE]00000$ // aligns with Small and Large pagesize respectively
MAddress ::= ^0x[0-9a-fA-F]+$
```

### Microkit's system definition types
- Memory Region

    Following [the definition from microkit](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L100-L111)
```
Type MemoryRegion{
size: MSize
page_size: PageSize //page_count = size / page_size
phys_addr: MAddress
}
```

- Mapped 
- Protection Domain
    
    Referencing from [protection domain definition](https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/tool/microkit/src/sdf.rs#L170-L194) from Microkit source code.
```
Type ProtectionDomain{
    priority: u8 // 0 - 255
    budget: u64
    period: u64
    // program_image: FilePath // TODO: elf images could be possibly replaced by a DSL or others, to be decided.
    mapping: Vector<MemoryRegion{SecLabel} *>
    irqs: Vector<u64> // 0 - ?
    setvars: Vector<SetVar> //SetVar is alias for mapped memory, multiple SetVar can point to the same mapped memory
    // child_pds: Vector<ProtectionDomain>
    // parent: u8 // 0-62
}
```

### name conversion
- variable (i.e., object) name `vid`
```
vid ::= ^[a-zA-Z_][a-zA-Z0-9_]*$
```

### security labels
Shall we extend the security label with richer information like [Jif's labeled types](https://www.cs.cornell.edu/jif/doc/jif-3.3.0/manual.html)?: 
```
SecLabel ::= High | Low
```

### (Shared) Memory regions:


Grammar for declaring a memory region as
```
MemoryRegion"{"SecLabel"}" vid "=" MemoryRegion"("MSize, PageSize, MAddress")"
```

Examples:
```
MemoryRegion{} eth0;
eth0 = MemoryRegion(0x10000, 0x10000, 0x5b040000);
```
or 
```
MemoryRegion eth_outer = MemoryRegion(0x10000, 0x10000, 0x5b040000);
```
>`pagesize` is parametric to the processor architectture underlying. `Page` is an abstraction in the capability system of seL4 (`Page Capability`) over the **Frame Object** in the hardwares (refer to Chapter 7 in [seL4 manual](https://sel4.systems/Info/Docs/seL4-manual-13.0.0.pdf) for more details.). For each architecture, there could be multiple page size supported (refer to Chapter 7.2 in [microkit manual](https://docs.sel4.systems/projects/microkit/manual/latest/microkit_user_manual.pdf) for more details.), for example, 

        AArch64: 0x1000 (4KiB) | 0x200000 (2MiB)

### Mapped Memory Region Permissions
```
Permission ::= r | w | x
```

### Security Level
```
Security ::= High | Low
```

### Protection Domain
```
struct ProtectionDomain{

}
```


## Execution - TODO.
### Initialisation Phase:
- Potential implementation logic: https://github.com/seL4/microkit/blob/d7da977bab18d206ed071fa4bf8fcd35162f5934/monitor/src/main.c#L103

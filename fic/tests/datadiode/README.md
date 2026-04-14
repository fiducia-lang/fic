# Datadiode Example

## Instructions

Follow instructions in `fic/DEVELOPER.md` to build `fic`.

To build datadiode example:

```bash
./target/debug/fic --emit=img --board=qemu_virt_aarch64 --build-profile=debug --search-path="./tests/datadiode/build" --report=report.txt --output=test.img tests/datadiode
```

To run:

```bash
qemu-system-aarch64 -machine virt,virtualization=on \
-cpu cortex-a53 \
-serial mon:stdio \
-device loader,file=test.img,addr=0x70000000,cpu-num=0 \
-m size=2G \
-nographic \
-netdev user,id=mynet0 \
-device virtio-net-device,netdev=mynet0,mac=52:55:00:d1:55:01
```

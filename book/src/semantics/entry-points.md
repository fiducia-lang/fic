# Entry Points

A protection domain does nothing until the platform calls it. The handlers
the platform calls are the PD's *entry points*, and a `proc` becomes one
with a `@bind` annotation:

```text
@bind(microkit.init)
proc Init() { ball! -> Skip; }

@bind(microkit.notified)
proc Notified() {
    ball? -> tally -> Skip;
    [io.keep_playing(rounds) != 0] ball! -> Notified()
 default Skip;
}
```

`@bind(<platform>.<entry>)` is platform-neutral: the parser records the
pairs on the process and decides nothing about them. The entry points a
platform has, and what each means, belong to that platform. A process
with no `@bind` is internal: it runs only when a bound process references
it.

## Microkit

Microkit is the platform fic targets, and it has two entry points:

| Entry | Microkit's | Runs |
| ----- | ---------- | ---- |
| `microkit.init` | `init()` | once, when the PD boots. See [Boot Initialisation](../items/init-process.md). |
| `microkit.notified` | `notified(channel)` | each time the kernel notifies the PD, for a channel message or an interrupt. |

Both are **mandatory**. Every protection domain binds both, and the front
end reports one that does not, naming the PD and the missing entry, before
any backend runs: `fic --check`, `--emit=xta` and `--emit=c` all stop.
Each entry point binds at most one process.

The `notified` process must be *receive-headed*: it starts by consuming
the message or interrupt that woke it (see
[Process Definitions](../items/process-blocks.md#annotations-bind)). The
generated C makes each receive or interrupt await in the process a
resume point that `notified()` dispatches to, and `init()` runs the boot
process.

A `microkit.` name other than `init` and `notified` is accepted by the
grammar and ignored.

## Choosing the platform

`--platform=<name>` asks `fic` to compile for one platform, and rejects a
name `fic` has no backend for; today that is `microkit`. Without it, `fic`
compiles whatever the annotations bind. A process may name several
platforms on one line, `@bind(microkit.notified, cheri.interrupt_handler)`:
the pairs for a platform `fic` does not target are kept and not used.

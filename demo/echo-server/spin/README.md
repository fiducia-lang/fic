<!--
    Copyright 2025, UNSW

    SPDX-License-Identifier: BSD-2-Clause
-->

# Spin models

See the [parent README](../README.md) for what these models are and where
they came from, and [mc_cheatsheet.md](../mc_cheatsheet.md) for installing
and running Spin.

## Files
- `copy/RxOnly.pml` and `virt_tx/TxOnly.pml`
  require a depth limit of 10000000
- `client/RxTx.pml` and `virt_rx/RxOnly.pml`
  require a depth limit of 100000000
- `driver/RxTx.pml` needs to be compiled with `gcc -DBITSTATE` and run
  also with a depth limit of 100000000. Verifying each of its RX and TX path
  separately is also possible, with each requiring a depth limit of 100000:
  - RX path: Comment out all lines and case blocks mentioning
    `ETH_TX_free`, `ETH_TX_active`, `IRQ_TX` and `HW_TX`
  - TX path: Comment out all lines and case blocks mentioning
    `ETH_RX_free`, `ETH_RX_active`, `IRQ_RX` and `HW_RX`

Exhaustive verification may take between seconds and minutes (see the comments
in each model file) and is successful if the search doesn't end prematurely
with `assertion violated (at depth ...)` or `invalid end state (at depth ...)`
and `Warning: Search not completed` - in these cases, it will also emit a
`mymodel.pml.trail` file which you can inspect using `spin -t -p mymodel.pml`.

To test this behaviour of Spin, you can introduce an `assert(false);` or a
deadlock by adding an unsatisfiable selection `if :: false -> skip; fi` - in
the latter case, inspecting the trail file with `spin -t -p` should identify an
end state where one of the processes is at the line number of mymodel.pml where
you introduced the deadlocking (unsatisfiable `if...fi`) selection statement.
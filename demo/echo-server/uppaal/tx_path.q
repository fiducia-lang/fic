A[] not deadlock

A[] ((!Tx_virt.Init && !Driver.Init && (forall (c : int[0,N-1]) !Clients(c).Init)) imply (size(free[0]) + size(active[0]) + size(hw_tx) + size(hw_tx_used) + (sum (c : int[0,N-1]) (size(free[2+c]) + size(active[2+c]))) == N*CAP))

A[] ((forall (c : int[0,N-1]) !Clients(c).Init) imply (size(free[0]) + size(active[0]) + size(hw_tx) + size(hw_tx_used) + (sum (c : int[0,N-1]) (size(free[2+c]) + size(active[2+c]))) == N*CAP))

A[] ((free[0].capacity != 0 && active[0].capacity != 0 && (forall (c : int[0,N-1]) (free[2+c].capacity != 0 && active[2+c].capacity != 0))) imply (size(free[0]) + size(active[0]) + size(hw_tx) + size(hw_tx_used) + (sum (c : int[0,N-1]) (size(free[2+c]) + size(active[2+c]))) == N*CAP))

A[] ((forall (c : int[0,N-1]) !Copiers(c).Init) imply (forall (c : int[0,N-1]) (size(free[2+2*N+c]) + size(active[2+2*N+c]) == CAP)))

A[] ((!Rx_virt.Init && !Driver.Init && (forall (c : int[0,N-1]) !Copiers(c).Init)) imply (size(free[1]) + size(active[1]) + size(hw_rx) + size(hw_rx_used) + (sum (c : int[0,N-1]) (size(free[2+N+c]) + size(active[2+N+c]))) == CAP))

A[] not deadlock

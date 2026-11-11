// The calls: the server answers all three, the client makes all three, and
// nothing deadlocks.
A[] not deadlock
E<> server.served == 3
E<> client.calls == 3
// One handshake per call: the model lets the client go on before the
// server has served it, which the platform does not.
E<> client.calls == 1 && server.served == 0

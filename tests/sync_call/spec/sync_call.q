// The calls: the server answers all three, the client makes all three, and
// nothing deadlocks.
A[] not deadlock
E<> server.served == 3
E<> client.calls == 3
// The client waits for each answer: it never counts a call the server has
// not yet served.
A[] client.calls <= server.served

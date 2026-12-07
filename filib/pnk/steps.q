// Neither end does what the other relies on it not to do: an index read
// again has moved on only as far as it may; the sender writes only a slot
// with no value in it and reports a loss only if the ring was full when it
// looked; the receiver reads only a slot with a value in it, and the value
// is the oldest.
A[] not (s.Bad or r.Bad)

// The indices are the count.
A[] held == (tail >= head ? tail - head : tail + 2 * N - head)

// No lost wake-up: a receiver parked on an ask that found the ring empty is
// notified of a value once the sender has finished putting it.
A[] (r.Parked and r.asked and held > 0 and s.Idle) imply pend

// An extra wake-up is possible: the receiver took the value itself, and is
// notified for it afterwards.
E<> (r.Parked and pend and held == 0)

// The ring fills, and a send is lost on a full one.
E<> (s.Head and s.full)

// Something can always move.
A[] not deadlock

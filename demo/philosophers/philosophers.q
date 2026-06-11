/* User-authored UPPAAL queries for the symmetric dining philosophers
   (Hoare CSP §2.5) — run with `verifyta` on the model from
   `fic demo/philosophers --emit=xta`.

   Index 0: deadlock-freedom. EXPECTED TO FAIL — the symmetric variant
   is the canonical deadlock: all philosophers lift their left fork
   and wait forever for the right one. */
A[] not deadlock

/* User-authored UPPAAL queries for the asymmetric dining philosophers
   (Hoare's right-handed fix, CSP §2.5.4) — run with `verifyta` on the
   model from `fic demo/philosophers-asymmetric --emit=xta`.

   Index 0: deadlock-freedom. Expected to HOLD — breaking the symmetry
   removes the circular wait. */
A[] not deadlock

/* Index 1: fairness — phil0's left-fork pickup eventually arrives at
   fork0. EXPECTED TO FAIL under pure UPPAAL semantics: there is no
   built-in process fairness, so runs that starve phil0 forever are
   admitted. Documents the gap until fairness is modelled explicitly. */
phil0.Phil --> fork0.L0

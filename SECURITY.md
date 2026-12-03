# Security policy

## Reporting a vulnerability

Please report a security problem privately, not in a public issue: on the
repository's [Security tab](https://github.com/fiducia-lang/fic/security),
choose **Report a vulnerability**. The report opens a private thread with the
maintainers.

It helps to include:

- what is affected: `fic`, `fire`, `filib` (the code linked into each
  protection domain), or the generated C or UPPAAL model;
- the version (`fic --version`) or the commit;
- the smallest `.fis`/`.fi` project, or input, that shows the problem;
- what you expected and what happened instead.

We aim to answer within a week.

## What counts

Fiducia's purpose is to keep the guarantees it states. So a security problem
here is, besides the usual ones (a crash or resource exhaustion on hostile
input, memory unsafety in `filib`):

- a program the information-flow check accepts although it lets high data
  reach a low observer;
- generated code that does not behave as the model `fire verify` checked;
- `fire verify` reporting as proved something it did not prove.

## Supported versions

Fixes go into `main` and the next release. Earlier releases are not patched.

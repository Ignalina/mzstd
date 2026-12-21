# Security Policy

## Supported versions

mzstd is pre-1.0. Security fixes land on `main` and ship in a new patch release
of the latest minor version. We do not patch older minor versions.

| Version | Supported |
| ------- | --------- |
| 0.2.x   | yes       |
| < 0.2   | no        |

## What counts as a vulnerability

The `mzstd` crate contains no `unsafe` code, so memory corruption there should be
impossible. A report that shows otherwise is especially welcome.

Report privately anything that lets untrusted input cause one of these problems:

- Memory unsafety, including in the `mzstd-ffi` C ABI.
- A panic, abort, or infinite loop in the decoder, the framed reader, or any
  other API documented to accept untrusted input.
- Memory or CPU use beyond the limits that a caller configured. These are the
  window, input, and output limits, and the dictionary sizes. An example is a
  decompression bomb that escapes those limits.
- Decoded output that differs from the original data without an error. An example
  is a checksum that the decoder should have verified but did not.

An encoder output that differs from zstd 1.6.0 but still decodes correctly is a
correctness bug, not a vulnerability. For such a bug, open a regular issue with
the "Output differs from zstd" template.

Code under `zstd-ffi/vendor/` is upstream zstd. mzstd uses it only as a test and
benchmark oracle. Report issues in that code to the
[zstd project](https://github.com/facebook/zstd/security).

## Reporting a vulnerability

Do not open a public issue, pull request, or discussion.

Report it through GitHub's private vulnerability reporting:
[open a security advisory][advisory]. Include:

- the affected version or commit and the enabled crate features
- the API that you called and its configuration (level, parameters, limits,
  dictionary)
- a minimal input that reproduces the problem (attach it to the advisory) and
  what you observed
- your assessment of the impact

## What to expect

- An acknowledgement within 7 days.
- An initial assessment within 30 days. If we confirm the report, it includes a
  fix plan.
- A coordinated release. We publish the fix together with a GitHub security
  advisory and, where appropriate, a [RustSec](https://rustsec.org/) advisory.
  We credit you unless you ask us not to.

Please give us a reasonable time to release a fix before you disclose the issue
publicly.

[advisory]: https://github.com/M-Compressors/mzstd/security/advisories/new

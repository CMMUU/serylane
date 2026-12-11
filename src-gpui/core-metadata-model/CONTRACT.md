# Serylane pinned app/core metadata preflight

Private, standard-library-only Rust draft. Matches caller-supplied inert labels
and digest declarations. Source evidence is the earlier pinned cloud proof:
Clash Verge Rev stable app v2.5.10, commit
`c83f7ad529c7c9cb3d2d54a0955ef8c1b22a411b`.

- The app's stable release and core choice are separate. Missing preference
  selects Stable; present preference must be exactly `verge-mihomo` or
  `verge-mihomo-alpha`. There is no fallback to another channel or ABI.
- Typed OS, architecture, ABI and variant derive from the intersection of
  pinned app release workflow targets and prebuild mappings: Windows MSVC
  x86_64/aarch64, macOS Intel/Apple Silicon, Linux GNU x86_64/aarch64 and
  Linux ARMv7 GNU hard-float. That is the upstream pinned app's data matrix,
  not a Serylane shipping or live support claim. Intel macOS Alpha has its
  own AMD64-v1 variant, not the Stable AMD64-v2 variant.
- The two input inventories are role-distinct but not authenticated by this
  crate. At most 64 items per list. The chosen pair must occur exactly
  once in each; app tag, variant and build basename must both equal the
  pin, including a Windows-only .exe suffix. Core version label, positive
  bounded size (up to 1 GiB), and exact lower-case 32-byte SHA-256 token
  must match across the two rows. No dynamic core version is inferred.
- Returns a metadata-only receipt. No OS, runtime, installation, network,
  file access, binary hash computation, process launch, URLs, credentials
  or path builder. Neither a filename nor a claimed digest grants trust.

## Integration gate

After explicit project/path approval, first confirm Serylane's actual packaged
matrix and signed core catalogue separate from the upstream app matrix. Keep
the candidate as an isolated selectable preference until real support is
known. Feed only scoped, validated metadata values through this library.
Authenticate the expected manifest independently, verify actual bytes/signature
and architecture/CPU requirements in their own authorized layer, and require
separate review of existing runtime authorization, health and rollback before
any switch. Those steps are deliberately not implemented. Synthetic fixture
assertions do not stand in for real-platform acceptance.

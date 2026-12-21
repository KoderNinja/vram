# Distributed memory research (not started)

Phase 8, deliberately not started while the local engine is incomplete. It will be a separate, optional component that the core engine never depends on.

Non-negotiable requirements before any code ships: mutual authentication, encrypted transport, per-node quotas, integrity verification, node revocation, failure recovery, and no unauthenticated memory sharing. Remote resources will never be presented as local RAM.

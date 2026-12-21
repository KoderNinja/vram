# Contributing

Thanks for helping build V-RAM.

## Ground rules

1. **No fabricated data.** If a value is not measured, return `Metric::Unavailable { reason }`. Never default to 0.
2. **Read-only adapters.** Anything that changes system state goes through an explicit, opt-in, documented path with rollback steps, and needs a maintainer's security review.
3. **Every claim needs a test or a benchmark.** Performance claims need `vram-bench` results with environment details.
4. **Keep platform code out of `core/`.**

## Workflow

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings -A clippy::field_reassign_with_default
cargo test --workspace
(cd dashboard && npm ci && npm run typecheck && npm test && npm run build)
```

- Add unit tests next to the code and integration tests under each crate's `tests/`.
- Use property tests (`proptest`) for parsers, serialization and invariants.
- Update `DEVELOPMENT_STATUS.md` when a component's status changes.
- Use conventional, descriptive commit messages.

## Testing system-level changes

Never test zram/swap changes on your primary machine. Use a VM (e.g. a cloud VM or `virt-manager`) and record kernel version and configuration in the PR.

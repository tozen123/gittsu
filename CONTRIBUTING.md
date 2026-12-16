# Contributing to gittsu

Thank you for contributing to gittsu. Every contribution must preserve repository data safety, crate architecture boundaries, and UI responsiveness.

## Development Workflow

1. Read [AGENTS.md](AGENTS.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/CODING_STANDARDS.md](docs/CODING_STANDARDS.md).
2. Ensure you are on the stable Rust toolchain specified in `rust-toolchain.toml` with `rustfmt` and `clippy` installed.
3. Keep changes focused and modular. Avoid mixing unrelated refactors with feature or bugfix changes.
4. Write unit, integration, or headless GPUI tests alongside implementation changes.
5. Update relevant documentation in `docs/` when behavior, contracts, or performance characteristics change.

## Required Local Checks

Before opening a pull request, run all verification gates from the repository root:

```powershell
cargo fmt --all -- --check
cargo check --workspace --all-targets --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
cargo build --release -p gittsu-app --locked
```

## Architectural Rules

- `gittsu-core` must remain pure domain logic with no GPUI, `gix`, or I/O dependencies.
- `gittsu-workspace` must communicate with Git through the injected `GitBackend` read and `GitOperations` write traits in `gittsu-core`.
- `gittsu-ui` must hold reusable presentation primitives and theme tokens with no repository state ownership.
- No `unsafe` code, `unwrap()`, `expect()`, `panic!()`, `todo!()`, `unimplemented!()`, or `dbg!()` in production code.
- Never weaken workspace lints or architecture tests to make CI pass.

For fixes involving writes, exercise both success and refusal in disposable repositories. Assert the target repository and compare the protected bytes. For races use barriers, an observable Git event or controlled GPUI dispatch. Include the [regression and smoke checks](docs/TESTING_STRATEGY.md) in your review notes. Build the small profile only on explicit request.

---
description: Comprehensive guidelines for idiomatic, safe, and performant Rust development.
globs: ["**/*.rs", "Cargo.toml"]
---

# Rust Best Practices & Standards

Follow these rules strictly when generating or modifying Rust code.

## 1. Core Principles
- **Zero-Unwrap Policy**: Never use `.unwrap()` or `.expect()`. Use `?` for error propagation or handle `None`/`Err` cases explicitly.
- **Safety First**: Avoid `unsafe` unless strictly necessary for performance or FFI. If used, it must include a `// SAFETY:` comment explaining why it is sound.
- **Strict Linting**: Assume `#[deny(warnings)]` is active. Code must be `clippy` clean.

## 2. Error Handling
- **Binaries**: Use `anyhow` for flexible error handling in application code.
- **Libraries**: Use `thiserror` to define structured, domain-specific error types.
- **Context**: Always provide context to errors using `.with_context(|| "...")` when using `anyhow`.

## 3. Idiomatic Patterns
- **Ownership & Borrowing**: Prefer passing `&str` over `&String` and `&[T]` over `&Vec<T>` in function signatures.
- **Functional Patterns**: Use iterators (`map`, `filter`, `fold`) over explicit `for` loops when it improves readability.
- **Newtype Pattern**: Use the Newtype pattern (e.g., `struct UserId(u64)`) to prevent primitive obsession and type mixing.
- **Constructors**: Follow the `Default` trait for empty states and `pub fn new(...) -> Self` for required parameters.

## 4. Performance & Memory
- **Collections**: Use `Vec::with_capacity()` if the size is known beforehand to minimize reallocations.
- **Cloning**: Avoid `.clone()` on expensive types unless necessary. Prefer borrowing.
- **Async**: Use `tokio` for async runtimes. Prefer `select!` over manual polling for concurrency.

## 5. Documentation & Testing
- **Doc Comments**: Every public item must have `///` documentation.
- **Unit Tests**: Place tests in a `mod tests` block at the bottom of the file with `#[cfg(test)]`.
- **Examples**: Include runnable examples in doc comments using ` ```rust ` blocks.

## 6. Project Organization & Workspace Management
- **Centralized Workspaces**: Always use a `[workspace]` at the root level (e.g., `f:\Rust Projects\Cargo.toml`) to share a single `target` directory and `Cargo.lock`. This prevents massive disk usage bloat (e.g., repeating 1.5GB build artifacts for every app).
- **The "Kernel" (Core) Pattern**: Abstract shared logic (file utilities, search algorithms, normalization) into a separate library crate (e.g., `antigravity_core`). Internal projects should reference this via `{ path = "../antigravity_core" }`.
- **Modules**: Organize by feature, not by type (e.g., `mod user` instead of `mod types`).
- **Imports**: Group imports: `std` first, then external crates, then local `crate::` or workspace members.

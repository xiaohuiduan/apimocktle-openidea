//! Tree-sitter adapters: recover the language-neutral `FileModel` from Java
//! and Kotlin syntax trees. Everything downstream (routes, parameters,
//! summaries, DTO schemas, export) lives in `spring` and `scan`.

pub(crate) mod common;
pub(crate) mod java;
pub(crate) mod kotlin;

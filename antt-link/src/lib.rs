// Copyright 2026 Anthropic PBC
// SPDX-License-Identifier: Apache-2.0
// Modified by VegaLabs from `rattle/bootstrap/image/main.rs` of the official source (ORIGINS.md).

//! Gathers what the compiler calls of AnTT. `chain/antt.ts` puts `antt.shims` here, which the official compiler wrote.

#[path = "antt.shims"]
mod shims;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

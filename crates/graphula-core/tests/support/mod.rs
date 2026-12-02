//! Shared support for the differential tests: a seeded generator of formula graphs and a
//! reference interpreter written from the specification.
//!
//! Each test file in `tests/` compiles this module on its own and uses only part of it.
#![allow(dead_code)]

pub mod common;
pub mod confusion;
pub mod generator;
pub mod geometry;
pub mod reference;
pub mod rng;

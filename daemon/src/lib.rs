//! V-RAM daemon library (the binary is a thin wrapper, so integration tests
//! can drive the real router and service loop).

pub mod api;
pub mod auth;
pub mod config;
pub mod lifecycle;
pub mod platform;
pub mod service;

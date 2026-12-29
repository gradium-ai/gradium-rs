#![doc = include_str!("../README.md")]

#[macro_use]
mod macros;

pub mod api;
pub mod auth;
pub mod client;

pub use auth::{ApiKey, Credentials, IdentityToken, WorkloadIdentity};
pub use client::{Client, Location};

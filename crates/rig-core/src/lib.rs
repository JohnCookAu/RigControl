//! RigControl core: everything that decides *what* the fans and lights should do.
//!
//! This crate never touches hardware, so all of it is unit-tested on any machine.
//! `rig-hw` reads sensors and applies the decisions; the service glues them together.

pub mod config;
pub mod control;
pub mod curve;
pub mod history;
pub mod ipc;
pub mod lighting;
pub mod safety;

pub use config::Config;
pub use curve::{Curve, CurvePoint};
pub use safety::{Decision, SafetyRules};

//! Facet's shared contract. `facetd` (pen service) and `facet-app` (settings app) both build on these types,
//! so the config file and the status file cannot drift between them.

pub mod config;
pub mod engine;
pub mod keys;
pub mod live;
pub mod status;

pub use config::{Config, ConfigError, DragAction, Mode, Trigger, Tuning};
pub use engine::{Engine, Geometry, Out, Raw, Top};
pub use live::PenLive;
pub use status::{DeviceStatus, Status};

#[cfg(test)]
mod tests;

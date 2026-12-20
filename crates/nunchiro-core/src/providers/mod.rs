//! Native model-router and external service providers (L2 domain module).
pub mod openrouter;
pub use nunchiro_wire::{
    OpenrouterAuthPhase, OpenrouterHarness, OpenrouterOverflowCap, OpenrouterStatus, ProviderReply,
    ProviderReq,
};

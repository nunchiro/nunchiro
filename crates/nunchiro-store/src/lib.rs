//! One database file for a home: the present state and its numbered history, changed together or not at all. The caller decides what a record means; here it is a kind, a key and a JSON text.
//!
//! Readers take the last saved state from memory and never wait for a disk. A state is published only after its COMMIT.
mod save;
mod schema;
mod state;
#[cfg(test)]
mod tests;

pub use save::{Cause, SaveError, Started, Store, Tx};
pub use state::{Record, State};

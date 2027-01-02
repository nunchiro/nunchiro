//! One database file for a home: the present state and its numbered history, changed together or not at all. The caller decides what a record means; for the engine it is a kind, a key and a JSON text. Only `form` knows the lists of the old files.
//!
//! Readers take the last saved state from memory and never wait for a disk. A state is published only after its COMMIT.
mod copies;
mod facts;
mod form;
pub mod home;
mod import;
mod save;
mod schema;
mod start;
mod state;
#[cfg(test)]
mod tests;

pub use copies::{Arriving, PutBack, StoreCopy, Told, copies, newest_good, put_back};
pub use facts::{Whose, Words};
pub use import::{Counts, OldFiles};
pub use save::{Cause, SaveError, Started, Store, Tx};
pub use schema::{check_copy, restore};
pub use state::{Line, Record, State};

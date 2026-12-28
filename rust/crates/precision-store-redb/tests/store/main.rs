//! Integration tests of the redb store against the store contract.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod contract;
#[cfg(test)]
#[cfg(feature = "fault-injection")]
mod power_cut;
#[cfg(test)]
mod reserved_write;
#[cfg(test)]
mod shared_store;
#[cfg(test)]
mod table_inspection;
#[cfg(test)]
mod transaction_measurement;

#[cfg(test)]
mod scoped_access;

#[cfg(test)]
mod metadata;

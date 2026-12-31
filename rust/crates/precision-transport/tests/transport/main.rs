//! The local endpoint, its record, its clients and the in-process transport, over a real pipe or socket.
//!
//! The modules are gated with `cfg(test)` so that the test-code allowances of the lint configuration cover them.

#[cfg(test)]
mod chosen_folder;
#[cfg(test)]
mod connection;
#[cfg(test)]
mod constants;
#[cfg(test)]
mod containment;
#[cfg(test)]
mod identity;
#[cfg(test)]
mod outcomes;
#[cfg(test)]
mod round_trip;
#[cfg(test)]
mod scripted_peer;
#[cfg(test)]
mod shutdown;
#[cfg(test)]
mod support;
#[cfg(test)]
#[cfg(windows)]
mod windows_access;

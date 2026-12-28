//! Names of the files and directories the pipeline writes under its output directory.

/// The compiled descriptor set, with the comments of the contract.
pub(crate) const DESCRIPTOR_SET_FILE: &str = "contract_descriptor.bin";

/// Directory of the wire types and service traits.
pub(crate) const WIRE_DIRECTORY: &str = "wire";

/// File that includes the wire types and service traits of every package.
pub(crate) const WIRE_INCLUDE_FILE: &str = "_connectrpc.rs";

/// Directory of the validators.
pub(crate) const VALIDATORS_DIRECTORY: &str = "validators";

/// File that includes the validators of every package in a module of its own.
pub(crate) const VALIDATORS_INCLUDE_FILE: &str = "validators.rs";

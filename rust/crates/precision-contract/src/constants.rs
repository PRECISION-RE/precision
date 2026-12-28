/// The descriptor set of the contract, with every imported file and the comments of the contract.
pub const DESCRIPTOR_SET: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/contract_descriptor.bin"));

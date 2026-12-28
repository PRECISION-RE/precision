#[derive(Debug)]
pub(in crate::derived::storage) struct SourceAccount;

impl precision_wire_model::ScratchAccount for SourceAccount {
    fn reserve(
        &self,
        _: u64,
        _: u64,
    ) -> Result<precision_wire_model::SourceScratchReceipt, precision_wire_model::ScratchRefusal>
    {
        Ok(precision_wire_model::SourceScratchReceipt::raw())
    }

    fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}

    fn admit_entries(&self, _: u64) -> Result<(), precision_wire_model::ScratchRefusal> {
        Ok(())
    }
}

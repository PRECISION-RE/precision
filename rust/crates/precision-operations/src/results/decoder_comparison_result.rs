use precision_disassembly::ComparisonReport;

/// The comparison of the two decoders over the code of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecoderComparisonResult {
    primary_decoder: String,
    secondary_decoder: String,
    report: ComparisonReport,
}

#[bon::bon]
impl DecoderComparisonResult {
    /// The result of comparing `primary_decoder` and `secondary_decoder`, as `report` records.
    #[must_use]
    #[builder]
    pub fn new(
        primary_decoder: String,
        secondary_decoder: String,
        report: ComparisonReport,
    ) -> Self {
        Self {
            primary_decoder,
            secondary_decoder,
            report,
        }
    }

    /// Name of the decoder that swept the code.
    #[must_use]
    pub fn primary_decoder(&self) -> &str {
        &self.primary_decoder
    }

    /// Name of the decoder that read at each instruction start of the first.
    #[must_use]
    pub fn secondary_decoder(&self) -> &str {
        &self.secondary_decoder
    }

    /// The positions compared and every disagreement found.
    #[must_use]
    pub const fn report(&self) -> &ComparisonReport {
        &self.report
    }
}

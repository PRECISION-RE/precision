use connectrpc::{ConnectError, ErrorCode};
use precision_binary_model::{InputIdentity, StageAddress, VirtualAddress};
use precision_claims::{ClaimId, ReturnBehavior};
use precision_contract::precision::analysis::v1 as analysis;
use precision_contract::precision::annotation::v1 as annotation;
use precision_contract::precision::location::v1::{ImageStage, StagedAddress};
use precision_contract::precision::query::v1 as wire;
use precision_loader::LoadedImage;
use precision_operations::{
    AddressPlacement, FunctionName, FunctionNameRole, FunctionRow, HoldingFunction,
    InstructionStanding, QueryError, ReferenceKey, ReferenceKind, ReferenceRow, RelationSupport,
    RowSupport, StoredReportIdentity, StringMatch, StringSearch, TextFilter, TextPattern,
};
use precision_pass_host::PassBudget;
use precision_resource_bounds::ResourceBounds;
use precision_static_analysis::{DEFAULT_MINIMUM_STRING_CHARACTERS, StringEncoding};

use super::fact_metadata_mapping::FactMetadataMapping;
use super::{StaticMapping, resource_failure};
use crate::ErrorCodes;

/// The order key of the strings of a report: the address and the encoding.
pub(crate) type StringKey = (VirtualAddress, StringEncoding);

/// Separates the two parts of the text of an order key.
const KEY_SEPARATOR: char = '/';

/// Separates the stage from the address in the text of an order key.
const STAGE_SEPARATOR: char = ':';

/// Wire projection of the focused queries.
#[derive(Debug)]
pub(crate) struct QueryMapping;

impl QueryMapping {
    /// The minimum string length of the analysis a request names.
    pub(crate) fn minimum_string_characters(requested: Option<u32>) -> u32 {
        requested.unwrap_or(DEFAULT_MINIMUM_STRING_CHARACTERS)
    }

    /// The strings a request keeps, its pattern compiled within `bounds`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for an encoding the contract does not define, and the refusals of [`Self::text_filter`].
    pub(crate) fn string_search<'a>(
        request: &'a wire::SearchStringsRequest,
        bounds: &ResourceBounds,
    ) -> Result<StringSearch<'a>, ConnectError> {
        let encoding = match request.encoding.as_known() {
            Some(analysis::StaticStringEncoding::STATIC_STRING_ENCODING_UNSPECIFIED) => None,
            Some(analysis::StaticStringEncoding::STATIC_STRING_ENCODING_ASCII) => {
                Some(StringEncoding::Ascii)
            }
            Some(analysis::StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE) => {
                Some(StringEncoding::Utf16Le)
            }
            None => {
                return Err(ConnectError::new(
                    ErrorCode::InvalidArgument,
                    "the string encoding is not defined",
                ));
            }
        };
        Ok(StringSearch::builder()
            .maybe_filter(Self::text_filter(
                request.text_filter.as_ref().map(Self::string_filter),
                bounds,
            )?)
            .maybe_encoding(encoding)
            .build())
    }

    /// The wire form of a string encoding.
    pub(crate) const fn encoding(encoding: StringEncoding) -> analysis::StaticStringEncoding {
        match encoding {
            StringEncoding::Ascii => analysis::StaticStringEncoding::STATIC_STRING_ENCODING_ASCII,
            StringEncoding::Utf16Le => {
                analysis::StaticStringEncoding::STATIC_STRING_ENCODING_UTF16_LE
            }
        }
    }

    /// One row of a string search, its text charged to the page budget.
    pub(crate) fn string_match(
        found: &StringMatch<'_>,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::StringMatch, ConnectError> {
        budget
            .charge_storage::<wire::StringMatch>(found.text.len())
            .map_err(resource_failure)?;
        Ok(wire::StringMatch {
            address: StagedAddress {
                stage: ImageStage::IMAGE_STAGE_RUNTIME_IMAGE.into(),
                address: found.address.get(),
                ..Default::default()
            }
            .into(),
            encoding: Self::encoding(found.encoding).into(),
            text: found.text.to_owned(),
            referencing_instructions: found.referencing_instructions,
            ..Default::default()
        })
    }

    /// The cursor text of a string order key.
    pub(crate) fn string_key_text((address, encoding): StringKey) -> String {
        let address = address.get();
        let encoding = Self::encoding(encoding) as i32;
        format!("{address}{KEY_SEPARATOR}{encoding}")
    }

    /// The order key a cursor text names.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for a text this listing never issues.
    pub(crate) fn string_key(text: &str) -> Result<StringKey, ConnectError> {
        let invalid =
            || ConnectError::new(ErrorCode::InvalidArgument, "the page token is not valid");
        let (address, encoding) = text.split_once(KEY_SEPARATOR).ok_or_else(invalid)?;
        let address = VirtualAddress::new(address.parse().map_err(|_| invalid())?);
        let code: i32 = encoding.parse().map_err(|_| invalid())?;
        let encoding = [StringEncoding::Ascii, StringEncoding::Utf16Le]
            .into_iter()
            .find(|&candidate| Self::encoding(candidate) as i32 == code)
            .ok_or_else(invalid)?;
        Ok((address, encoding))
    }

    /// Coverage of a query that examines every row of a report whose evidence never covers the whole image.
    pub(crate) fn partial_evidence() -> wire::QueryCoverage {
        wire::QueryCoverage {
            report_scan: wire::Coverage::COVERAGE_COMPLETE.into(),
            image_evidence: wire::Coverage::COVERAGE_PARTIAL.into(),
            ..Default::default()
        }
    }

    /// The address a request names, in the stage it names.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for an absent address, an absent number or an undeclared stage.
    pub(crate) fn address(
        address: Option<&wire::QueriedAddress>,
    ) -> Result<StageAddress, ConnectError> {
        let required = || ConnectError::new(ErrorCode::InvalidArgument, "the address is required");
        let address = address.ok_or_else(required)?;
        super::stage_mapping::StageMapping::parse_address(
            address.stage,
            address.address.ok_or_else(required)?,
        )
    }

    /// The wire form of an address with its stage.
    pub(crate) fn staged(address: StageAddress) -> StagedAddress {
        super::stage_mapping::StageMapping::address(address)
    }

    /// The wire form of where a queried address stands.
    pub(crate) const fn placement(placement: AddressPlacement) -> wire::AddressPlacement {
        match placement {
            AddressPlacement::OutsideImage => {
                wire::AddressPlacement::ADDRESS_PLACEMENT_OUTSIDE_IMAGE
            }
            AddressPlacement::WithoutFileBytes => {
                wire::AddressPlacement::ADDRESS_PLACEMENT_WITHOUT_FILE_BYTES
            }
            AddressPlacement::FileBacked => wire::AddressPlacement::ADDRESS_PLACEMENT_FILE_BACKED,
        }
    }

    /// The wire form of how an instruction reaches what it refers to.
    pub(super) const fn reference_kind(kind: ReferenceKind) -> wire::ReferenceKind {
        match kind {
            ReferenceKind::Call => wire::ReferenceKind::REFERENCE_KIND_CALL,
            ReferenceKind::TailCall => wire::ReferenceKind::REFERENCE_KIND_TAIL_CALL,
            ReferenceKind::Branch => wire::ReferenceKind::REFERENCE_KIND_BRANCH,
            ReferenceKind::SwitchCase => wire::ReferenceKind::REFERENCE_KIND_SWITCH_CASE,
            ReferenceKind::CallThroughSlot => wire::ReferenceKind::REFERENCE_KIND_CALL_THROUGH_SLOT,
            ReferenceKind::JumpThroughSlot => wire::ReferenceKind::REFERENCE_KIND_JUMP_THROUGH_SLOT,
            ReferenceKind::UnresolvedCall => wire::ReferenceKind::REFERENCE_KIND_UNRESOLVED_CALL,
            ReferenceKind::UnresolvedJump => wire::ReferenceKind::REFERENCE_KIND_UNRESOLVED_JUMP,
            ReferenceKind::UnresolvedTransfer => {
                wire::ReferenceKind::REFERENCE_KIND_UNRESOLVED_TRANSFER
            }
            ReferenceKind::DataMemory => wire::ReferenceKind::REFERENCE_KIND_DATA_MEMORY,
            ReferenceKind::DataImmediate => wire::ReferenceKind::REFERENCE_KIND_DATA_IMMEDIATE,
            ReferenceKind::TableSlot => wire::ReferenceKind::REFERENCE_KIND_TABLE_SLOT,
            ReferenceKind::Jump => wire::ReferenceKind::REFERENCE_KIND_JUMP,
            ReferenceKind::Data => wire::ReferenceKind::REFERENCE_KIND_DATA,
        }
    }

    /// The wire form of what supports a statement.
    pub(super) const fn row_support(support: RowSupport) -> wire::RowSupport {
        match support {
            RowSupport::ReportCandidate => wire::RowSupport::ROW_SUPPORT_REPORT_CANDIDATE,
            RowSupport::Claimed => wire::RowSupport::ROW_SUPPORT_CLAIM,
            RowSupport::Excluded => wire::RowSupport::ROW_SUPPORT_EXCLUDED_BY_CLAIM,
            RowSupport::Contested => wire::RowSupport::ROW_SUPPORT_CONTESTED,
        }
    }

    fn claim_ids(claims: &[ClaimId]) -> Vec<String> {
        claims.iter().map(ToString::to_string).collect()
    }

    /// The wire form of whether an instruction starts at a queried source.
    pub(crate) const fn instruction_standing(
        standing: Option<InstructionStanding>,
    ) -> wire::InstructionStanding {
        match standing {
            None => wire::InstructionStanding::INSTRUCTION_STANDING_UNSPECIFIED,
            Some(InstructionStanding::Instruction) => {
                wire::InstructionStanding::INSTRUCTION_STANDING_INSTRUCTION
            }
            Some(InstructionStanding::InsideInstruction) => {
                wire::InstructionStanding::INSTRUCTION_STANDING_INSIDE_INSTRUCTION
            }
            Some(InstructionStanding::NotDecoded) => {
                wire::InstructionStanding::INSTRUCTION_STANDING_NOT_DECODED
            }
        }
    }

    /// One row of a reference query, its lists charged to the page budget.
    pub(crate) fn reference(
        row: &ReferenceRow,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::Reference, ConnectError> {
        let claims = row.relations.iter().fold(0_usize, |bytes, relation| {
            bytes
                .saturating_add(size_of_val(relation.claims.as_slice()))
                .saturating_add(size_of_val(relation.excluding_claims.as_slice()))
        });
        budget
            .charge_storage::<wire::Reference>(
                size_of_val(row.containing_functions.as_slice())
                    .saturating_add(size_of_val(row.relations.as_slice()))
                    .saturating_add(claims),
            )
            .map_err(resource_failure)?;
        Ok(wire::Reference {
            source: Self::staged(row.source).into(),
            destination: row.destination.map(Self::staged).into(),
            kind: Self::reference_kind(row.kind).into(),
            relations: Self::relations(&row.relations),
            containing_functions: row
                .containing_functions
                .iter()
                .map(|entry| entry.get())
                .collect(),
            ..Default::default()
        })
    }

    /// The wire form of what supports each relation of a row.
    pub(super) fn relations(relations: &[RelationSupport]) -> Vec<wire::RelationSupport> {
        relations
            .iter()
            .map(|relation| wire::RelationSupport {
                relation: FactMetadataMapping::reference_kind(relation.relation).into(),
                support: Self::row_support(relation.support).into(),
                claim_ids: Self::claim_ids(&relation.claims),
                excluding_claim_ids: Self::claim_ids(&relation.excluding_claims),
                ..Default::default()
            })
            .collect()
    }

    /// The wire form of the names claims give an address.
    pub(super) fn names(names: &[FunctionName]) -> Vec<wire::FunctionName> {
        names.iter().map(Self::name).collect()
    }

    /// The wire form of one name, without the address it is set at.
    pub(super) fn name(name: &FunctionName) -> wire::FunctionName {
        wire::FunctionName {
            name: name.text.clone(),
            role: match name.role {
                FunctionNameRole::Primary => wire::FunctionNameRole::FUNCTION_NAME_ROLE_PRIMARY,
                FunctionNameRole::Alias => wire::FunctionNameRole::FUNCTION_NAME_ROLE_ALIAS,
                FunctionNameRole::Contested => wire::FunctionNameRole::FUNCTION_NAME_ROLE_CONTESTED,
            }
            .into(),
            stage: super::stage_mapping::StageMapping::stage(name.stage).into(),
            claim_ids: Self::claim_ids(&name.claims),
            ..Default::default()
        }
    }

    /// One function holding a queried address.
    pub(crate) fn holding_function(holding: &HoldingFunction) -> wire::ContainingFunction {
        wire::ContainingFunction {
            entry: holding.entry.get(),
            support: Self::row_support(holding.support).into(),
            claim_ids: Self::claim_ids(&holding.claims),
            ..Default::default()
        }
    }

    /// The address a cursor text of an address-ordered listing names.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for a text this listing never issues.
    pub(crate) fn address_key(text: &str) -> Result<VirtualAddress, ConnectError> {
        text.parse().map(VirtualAddress::new).map_err(|_| {
            ConnectError::new(ErrorCode::InvalidArgument, "the page token is not valid")
        })
    }

    /// The cursor text of the order key of a reference row.
    pub(crate) fn reference_key_text((source, destination): ReferenceKey) -> String {
        let text = |address: StageAddress| {
            let stage = super::stage_mapping::StageMapping::stage(address.stage()) as i32;
            format!("{stage}{STAGE_SEPARATOR}{}", address.get())
        };
        let destination = destination.map_or_else(String::new, text);
        format!("{}{KEY_SEPARATOR}{destination}", text(source))
    }

    /// The order key a reference cursor text names.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for a text this listing never issues.
    pub(crate) fn reference_key(text: &str) -> Result<ReferenceKey, ConnectError> {
        let invalid =
            || ConnectError::new(ErrorCode::InvalidArgument, "the page token is not valid");
        let parse = |text: &str| -> Result<StageAddress, ConnectError> {
            let (stage, address) = text.split_once(STAGE_SEPARATOR).ok_or_else(invalid)?;
            let stage: i32 = stage.parse().map_err(|_| invalid())?;
            let address = address.parse().map_err(|_| invalid())?;
            super::stage_mapping::StageMapping::parse_address(stage.into(), address)
        };
        let (source, destination) = text.split_once(KEY_SEPARATOR).ok_or_else(invalid)?;
        let destination = (!destination.is_empty())
            .then(|| parse(destination))
            .transpose()?;
        Ok((parse(source)?, destination))
    }

    /// The filter of a text a request asks for, as whether it is a pattern and the text it gives.
    pub(crate) fn string_filter(filter: &wire::search_strings_request::TextFilter) -> (bool, &str) {
        match filter {
            wire::search_strings_request::TextFilter::Literal(text) => (false, text),
            wire::search_strings_request::TextFilter::Pattern(text) => (true, text),
        }
    }

    /// The filter of a name a request asks for, as whether it is a pattern and the text it gives.
    pub(crate) fn name_filter(filter: &wire::list_functions_request::NameFilter) -> (bool, &str) {
        match filter {
            wire::list_functions_request::NameFilter::Literal(text) => (false, text),
            wire::list_functions_request::NameFilter::Pattern(text) => (true, text),
        }
    }

    /// The filter a literal or a pattern states, the pattern compiled within `bounds`.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for a text that is no expression, `resource_exhausted` for one above a bound.
    pub(crate) fn text_filter<'a>(
        requested: Option<(bool, &'a str)>,
        bounds: &ResourceBounds,
    ) -> Result<Option<TextFilter<'a>>, ConnectError> {
        match requested {
            None => Ok(None),
            Some((false, literal)) => Ok(Some(TextFilter::Literal(literal))),
            Some((true, pattern)) => TextPattern::compile(pattern, bounds)
                .map(|compiled| Some(TextFilter::Pattern(Box::new(compiled))))
                .map_err(|refused| ErrorCodes::of(QueryError::Pattern(refused).into())),
        }
    }

    /// The runtime addresses of the two ends of the range of a function search.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for an end that [`Self::range_end`] refuses, and for a first end above the last.
    pub(crate) fn range(
        image: &LoadedImage,
        first: Option<&wire::QueriedAddress>,
        last: Option<&wire::QueriedAddress>,
    ) -> Result<(Option<VirtualAddress>, Option<VirtualAddress>), ConnectError> {
        let first = Self::range_end(image, first)?;
        let last = Self::range_end(image, last)?;
        if let (Some(first), Some(last)) = (first, last)
            && first > last
        {
            return Err(ConnectError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "the range is reversed: its first address {:#010x} is above its last address {:#010x}",
                    first.get(),
                    last.get()
                ),
            ));
        }
        Ok((first, last))
    }

    /// The runtime address of one end of a range.
    ///
    /// # Errors
    ///
    /// `invalid_argument` for an undeclared stage or a file offset the image maps nowhere.
    fn range_end(
        image: &LoadedImage,
        end: Option<&wire::QueriedAddress>,
    ) -> Result<Option<VirtualAddress>, ConnectError> {
        let Some(end) = end else {
            return Ok(None);
        };
        match Self::address(Some(end))? {
            StageAddress::RuntimeImage(runtime) => Ok(Some(runtime)),
            offset @ StageAddress::FileImage(_) => AddressPlacement::locate(image, offset)
                .0
                .map(Some)
                .ok_or_else(|| {
                    ConnectError::new(
                        ErrorCode::InvalidArgument,
                        "the file offset of a range end is mapped nowhere in the image",
                    )
                }),
        }
    }

    /// One function of a listing, its names charged to the page budget.
    pub(crate) fn function(
        row: &FunctionRow,
        budget: &mut PassBudget<'_>,
    ) -> Result<wire::Function, ConnectError> {
        let names = row
            .names
            .iter()
            .fold(0_usize, |bytes, name| bytes.saturating_add(name.text.len()));
        budget
            .charge_storage::<wire::Function>(
                names
                    .saturating_add(row.import.as_ref().map_or(0, String::len))
                    .saturating_add(size_of_val(row.returns.as_slice()))
                    .saturating_add(size_of_val(row.coverage_claims.as_slice())),
            )
            .map_err(resource_failure)?;
        Ok(wire::Function {
            entry: row.entry.get(),
            names: Self::names(&row.names),
            thunk: row.thunk.as_ref().map(StaticMapping::resolution).into(),
            import: row.import.clone(),
            seed_origins: row
                .seed_origins
                .iter()
                .map(|&origin| StaticMapping::origin(origin).into())
                .collect(),
            block_count: row.block_count,
            returns: row
                .returns
                .iter()
                .map(|returns| wire::FunctionReturn {
                    behavior: match returns.behavior {
                        ReturnBehavior::Returns => {
                            annotation::ReturnBehavior::RETURN_BEHAVIOR_RETURNS
                        }
                        ReturnBehavior::DoesNotReturn => {
                            annotation::ReturnBehavior::RETURN_BEHAVIOR_DOES_NOT_RETURN
                        }
                    }
                    .into(),
                    claim_ids: Self::claim_ids(&returns.claims),
                    stage: super::stage_mapping::StageMapping::stage(returns.stage).into(),
                    support: Self::row_support(returns.support).into(),
                    ..Default::default()
                })
                .collect(),
            coverage: Self::row_support(row.coverage).into(),
            coverage_claim_ids: Self::claim_ids(&row.coverage_claims),
            ..Default::default()
        })
    }

    /// The citation of the stored report an answer was read from.
    pub(crate) fn citation(identity: &StoredReportIdentity) -> analysis::StaticReportCitation {
        let key = identity.key();
        let text = |digest: InputIdentity| digest.to_string();
        analysis::StaticReportCitation {
            input: text(*key.identity().input()),
            producer: key.identity().producer().name().as_str().to_owned(),
            producer_version: key.identity().producer().version().as_str().to_owned(),
            configuration: text(key.identity().configuration().identity()),
            incarnation: text(key.incarnation()),
            witness: text(key.witness()),
            content: text(identity.content()),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_string_key_survives_the_round_trip_through_its_cursor_text() {
        for key in [
            (VirtualAddress::new(0), StringEncoding::Ascii),
            (VirtualAddress::new(u64::MAX), StringEncoding::Utf16Le),
        ] {
            let text = QueryMapping::string_key_text(key);
            assert_eq!(QueryMapping::string_key(&text).unwrap(), key);
        }
        for text in ["", "1", "1/0", "1/9", "x/1", "1/1/1"] {
            assert!(QueryMapping::string_key(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn a_reference_key_survives_the_round_trip_through_its_cursor_text() {
        let source = StageAddress::RuntimeImage(VirtualAddress::new(u64::MAX));
        let destination = StageAddress::FileImage(precision_binary_model::FileOffset::new(0));
        for key in [(source, Some(destination)), (destination, None)] {
            let text = QueryMapping::reference_key_text(key);
            assert_eq!(QueryMapping::reference_key(&text).unwrap(), key);
        }
        for text in ["", "2:1", "0:1/", "9:1/", "2:x/", "2:1/2"] {
            assert!(QueryMapping::reference_key(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn an_unspecified_encoding_keeps_both_encodings() {
        let request = wire::SearchStringsRequest::default();
        let bounds = ResourceBounds::default();
        let search = QueryMapping::string_search(&request, &bounds).unwrap();
        assert!(search.encoding.is_none());
        assert!(search.filter.is_none());
    }
}

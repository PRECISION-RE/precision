use precision_binary_model::InputIdentity;
use precision_claims::{Claim, ClaimId, NamespaceId};
use precision_project_format::{encode_identity, encode_record};
use precision_resource_bounds::ScopedMemory;
use precision_resource_bounds::{ResourceBounds, RunAttestation};
use precision_store::{Store, StoreWriter};
use precision_store_redb::RedbStore;

use super::super::control::NamespaceControl;
use super::super::location::EditionLocation;
use super::super::production::NamespaceProduction;
use super::index_fixture::{expected_index_bytes, expected_keys};
use crate::derived::storage::kind_counts::KindCounts;
use crate::derived::storage::namespace_rows::RowsDigest;
use crate::derived::tests::support::ordinal_rows;
use crate::derived::{FamilyTables, NamespaceState, PendingCause};
use crate::schema::FamilyGeneration;

use crate::derived::storage::editions::claim_fixtures;

#[path = "../../../../../../precision-claims/tests/claim_fixtures/large_claim.rs"]
mod large_claim;

/// Complete Claim with comment metadata larger than the borrowed consumer workspace.
pub(crate) fn large_comment_claim() -> precision_claims::Claim {
    large_claim::large_comment_claim(claim_fixtures::identity::golden_claim().content())
}

/// Ordered actual models for every candidate item kind and both claim indexes.
pub(crate) fn all_kinds_candidate() -> crate::derived::DerivedNamespace {
    use precision_claims::{Claim, NativeQualification, ReadCertificate};
    let header = crate::derived::tests::support::stored_header();
    let mut claims: Vec<Claim> = claim_fixtures::identity::identity_claims()
        .into_iter()
        .map(|(claim, _)| claim)
        .collect();
    claims.sort_by_key(Claim::id);
    let [
        (_, read),
        (_, reference),
        (_, return_read),
        (_, return_query),
        (_, refusal),
    ] = ordinal_rows();
    let mut candidate = crate::derived::DerivedNamespace::builder()
        .recipe(header.recipe)
        .claims(claims)
        .reads(ReadCertificate::new(vec![
            serde_json::from_slice(&read).unwrap(),
        ]))
        .qualification(NativeQualification {
            references: vec![serde_json::from_slice(&reference).unwrap()],
            return_reads: vec![serde_json::from_slice(&return_read).unwrap()],
            return_queries: vec![serde_json::from_slice(&return_query).unwrap()],
            mapping: header.mapping.unwrap(),
            refusals: vec![serde_json::from_slice(&refusal).unwrap()],
        })
        .read_revision(header.read_revision.unwrap())
        .state(NamespaceState::Current)
        .build();
    candidate.evidence = header.evidence;
    candidate
}

pub(crate) struct ItemFixture {
    pub(crate) store: RedbStore,
    pub(crate) tables: FamilyTables,
    pub(crate) source: EditionLocation,
    pub(crate) counts: KindCounts,
    pub(crate) item_bytes: u64,
    pub(crate) index_bytes: u64,
    pub(crate) memory: u64,
    pub(crate) digest: InputIdentity,
    pub(crate) claim_owner: Vec<u8>,
    pub(crate) identity_violation: Option<(ClaimId, ClaimId)>,
    has_qualification: bool,
    directory: tempfile::TempDir,
}

/// Original canonical values of all six kinds with independently framed physical and logical keys.
pub(crate) fn item_fixture() -> ItemFixture {
    item_fixture_with_header(&crate::derived::tests::support::stored_header())
}

/// Original canonical items with their actual mapping and producing evidence.
pub(crate) fn item_fixture_with_qualification() -> ItemFixture {
    item_fixture_with_damage(
        &crate::derived::tests::support::stored_header(),
        &RunAttestation::default(),
        None,
        true,
    )
}

/// Independently framed source rows and indexes under the supplied recipe's namespace.
pub(crate) fn item_fixture_with_header(header: &crate::derived::NamespaceHeader) -> ItemFixture {
    item_fixture_with_attestation(header, &RunAttestation::default())
}

/// Original complete source rows with the supplied coherent producing capacities.
pub(crate) fn item_fixture_with_attestation(
    header: &crate::derived::NamespaceHeader,
    attestation: &RunAttestation,
) -> ItemFixture {
    item_fixture_with_damage(header, attestation, None, false)
}

/// Which of the two incompatible identities owns the retained item's physical key.
#[derive(Debug, Clone, Copy)]
pub(crate) enum RetainedClaimKey {
    Derived,
    Declared,
}

#[derive(Clone, Copy)]
enum FirstClaimDamage {
    Identity(RetainedClaimKey),
    UnknownMember,
}

/// The invalid object is already part of the production digest when the project opens.
pub(crate) fn item_fixture_with_unknown_claim_member() -> ItemFixture {
    item_fixture_with_damage(
        &crate::derived::tests::support::stored_header(),
        &RunAttestation::default(),
        Some(FirstClaimDamage::UnknownMember),
        false,
    )
}

/// A real catalogue whose measures include a stored Claim with an invalid identity.
pub(crate) fn item_fixture_with_claim_identity_mismatch(key: RetainedClaimKey) -> ItemFixture {
    item_fixture_with_damage(
        &crate::derived::tests::support::stored_header(),
        &RunAttestation::default(),
        Some(FirstClaimDamage::Identity(key)),
        false,
    )
}

/// Identity no claim of the fixture has.
const MISMATCHED_CLAIM: ClaimId = ClaimId::from_digest([0xa5; 32]);

/// Item rows under their logical keys, in key order, with the bytes their index rows take.
struct LogicalItems {
    rows: Vec<(Vec<u8>, Vec<u8>)>,
    counts: KindCounts,
    index_bytes: u64,
}

/// Rows of `claims` and of one value of every ordinal kind.
///
/// The chosen damage is included before the content digest and the row measures are computed.
fn logical_items(
    namespace: NamespaceId,
    claims: &[(Claim, &str)],
    damage: Option<FirstClaimDamage>,
    owner_id: impl Fn(usize, ClaimId) -> ClaimId,
) -> LogicalItems {
    let mut rows = Vec::new();
    let mut counts = KindCounts::default();
    let mut index_bytes = 0;
    for (index, (claim, expected)) in claims.iter().enumerate() {
        assert_eq!(claim.id().to_string(), *expected);
        let mut key = namespace.identity().digest().to_vec();
        key.push(1);
        key.extend_from_slice(owner_id(index, claim.id()).digest());
        let mut value = encode_record(&claim).unwrap();
        if index == 0 && matches!(damage, Some(FirstClaimDamage::UnknownMember)) {
            value = br#"{"other":1}"#.to_vec();
        }
        if index == 0 && matches!(damage, Some(FirstClaimDamage::Identity(_))) {
            let actual = String::from_utf8(value).unwrap();
            let changed = actual.replacen(
                &format!(r#""id":"{}""#, claim.id()),
                &format!(r#""id":"{MISMATCHED_CLAIM}""#),
                1,
            );
            assert_ne!(changed, actual);
            assert_eq!(changed.len(), actual.len());
            value = changed.into_bytes();
        }
        index_bytes += expected_index_bytes(&claim.content().element());
        rows.push((key, value));
        counts.claims += 1;
    }
    for ((kind, value), tag) in ordinal_rows().into_iter().zip([2, 3, 4, 5, 6]) {
        assert_eq!(kind.tag(), tag);
        let mut key = namespace.identity().digest().to_vec();
        key.push(tag);
        key.extend_from_slice(&0_u64.to_be_bytes());
        rows.push((key, value));
        *counts.counter_mut(kind) += 1;
    }
    rows.sort_by(|left, right| left.0.cmp(&right.0));
    LogicalItems {
        rows,
        counts,
        index_bytes,
    }
}

fn item_fixture_with_damage(
    header: &crate::derived::NamespaceHeader,
    attestation: &RunAttestation,
    damage: Option<FirstClaimDamage>,
    has_qualification: bool,
) -> ItemFixture {
    let (directory, store) = fixture_store(damage.is_some());
    let mismatched_key = match damage {
        Some(FirstClaimDamage::Identity(key)) => Some(key),
        None | Some(FirstClaimDamage::UnknownMember) => None,
    };
    let tables = FamilyTables::of(FamilyGeneration::FIRST);
    let namespace = header.recipe.namespace().unwrap();
    let claims = claim_fixtures::identity::identity_claims();
    let owner_id = |index, derived| match (index, mismatched_key) {
        (0, Some(RetainedClaimKey::Declared)) => MISMATCHED_CLAIM,
        _ => derived,
    };
    let LogicalItems {
        rows,
        counts,
        index_bytes,
    } = logical_items(namespace, &claims, damage, owner_id);
    let (digest, item_bytes, memory) = measure_rows(&rows);
    let attestation_bytes = encode_identity(attestation).unwrap();
    let production = NamespaceProduction {
        namespace,
        recipe: &header.recipe,
        read_revision: header.read_revision,
        mapping: header.mapping.filter(|_| has_qualification),
        evidence: header.evidence.filter(|_| has_qualification),
        bytes: item_bytes + index_bytes,
        memory,
        counts,
        content_digest: digest,
        producing_attestation: Some(InputIdentity::of_content(&attestation_bytes)),
    };
    let bounds = ResourceBounds::default();
    let workspace = ScopedMemory::new(&bounds);
    let source = EditionLocation {
        namespace,
        edition: production.identity_in(&workspace).unwrap(),
    };
    assert_eq!(workspace.retained_bytes(), 0);
    let control = NamespaceControl {
        observed: source.edition,
        confirmed: None,
        state: NamespaceState::Pending {
            cause: PendingCause::ReconstructionRequired,
        },
    };
    let mut writer = store.write().unwrap();
    let mut claim_owner = None;
    for (ordinal, (claim, _)) in claims.iter().enumerate() {
        let element = claim.content().element();
        let (owner, index) = expected_keys(source, owner_id(ordinal, claim.id()), &element);
        assert_eq!(
            (owner.len() + index.len()) as u64,
            expected_index_bytes(&element)
        );
        writer.put(tables.owners().unwrap(), &owner, &[]).unwrap();
        writer.put(tables.elements().unwrap(), &index, &[]).unwrap();
        claim_owner.get_or_insert(owner);
    }
    for (logical, value) in rows {
        let mut key = source.key().to_vec();
        key.extend_from_slice(&logical[32..]);
        writer.put(tables.items().unwrap(), &key, &value).unwrap();
    }
    for (table, key, value) in [
        (
            tables.namespaces(),
            source.key().as_slice(),
            encode_record(&production).unwrap(),
        ),
        (
            tables.namespaces(),
            namespace.identity().digest().as_slice(),
            encode_record(&control).unwrap(),
        ),
        (
            tables.attestations(),
            source.key().as_slice(),
            attestation_bytes,
        ),
    ] {
        writer.put(table.unwrap(), key, &value).unwrap();
    }
    writer.commit().unwrap();
    ItemFixture {
        store,
        tables,
        source,
        counts,
        item_bytes,
        index_bytes,
        memory,
        digest,
        claim_owner: claim_owner.unwrap(),
        identity_violation: mismatched_key.map(|_| (MISMATCHED_CLAIM, claims[0].0.id())),
        has_qualification,
        directory,
    }
}

fn fixture_store(use_project: bool) -> (tempfile::TempDir, RedbStore) {
    if use_project {
        let (directory, journal) = crate::derived::tests::support::project();
        drop(journal);
        let store = crate::derived::tests::support::store(&directory);
        (directory, store)
    } else {
        let directory = tempfile::tempdir().unwrap();
        let store = RedbStore::open(&directory.path().join("source-items.redb")).unwrap();
        (directory, store)
    }
}

fn measure_rows(rows: &[(Vec<u8>, Vec<u8>)]) -> (InputIdentity, u64, u64) {
    let mut digest = RowsDigest::new();
    let mut item_bytes = 0;
    let mut memory = 0;
    for (key, value) in rows {
        digest.update(key, value);
        item_bytes += (key.len() + 32 + value.len()) as u64;
        memory += value.len() as u64;
    }
    (digest.finish(), item_bytes, memory)
}

impl ItemFixture {
    /// Transfers the original temporary project and its open database.
    pub(crate) fn into_project_parts(self) -> (tempfile::TempDir, RedbStore) {
        (self.directory, self.store)
    }

    /// Installs the directory, logical route and exact root around the independently framed source rows.
    pub(crate) fn install_catalogue(&self) {
        use crate::constants::STATE_TABLE;
        use crate::derived::DERIVED_CATALOG_KEY;
        use crate::derived::storage::{CatalogRoot, route_bytes_of};
        use crate::derived::usage::family_row_bytes;
        use crate::schema::{
            FamilyDescriptor, LAYOUT_SELECTOR_KEY, LayoutSelector, NamespaceRoute,
        };
        let bounds = precision_resource_bounds::ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&bounds);
        let namespace = self.source.namespace;
        let mut writer = self.store.write().unwrap();
        writer
            .put(
                STATE_TABLE,
                LAYOUT_SELECTOR_KEY,
                &LayoutSelector::first().encode(),
            )
            .unwrap();
        writer
            .put(
                STATE_TABLE,
                &FamilyDescriptor::key(self.tables.generation()),
                &FamilyDescriptor::active(self.tables.generation()).encode(),
            )
            .unwrap();
        writer
            .put(
                STATE_TABLE,
                &NamespaceRoute::key(namespace.identity().digest()),
                &NamespaceRoute::of(self.tables.generation()).encode(),
            )
            .unwrap();
        let root = CatalogRoot {
            incarnation: InputIdentity::of_content(b"complete-source-fixture"),
            revision: crate::Sequence::new(0),
            namespace_count: 1,
            cumulative_bytes: family_row_bytes(
                &writer,
                self.tables.generation(),
                &memory,
                &mut || Ok(std::ops::ControlFlow::Continue(())),
            )
            .unwrap()
            .continue_value()
            .expect("family census completes")
                + route_bytes_of(namespace),
        };
        writer
            .put(
                self.tables.catalog().unwrap(),
                DERIVED_CATALOG_KEY,
                &encode_record(&root).unwrap(),
            )
            .unwrap();
        writer.commit().unwrap();
    }

    /// Fixed producing measures derived from the independently framed fixture rows.
    pub(in crate::derived::storage) fn recorded_measures(
        &self,
    ) -> crate::derived::storage::namespace_measures::NamespaceMeasures {
        crate::derived::storage::namespace_measures::NamespaceMeasures {
            counts: self.counts,
            bytes: self.item_bytes + self.index_bytes,
            memory: self.memory,
            content_digest: self.digest,
            mapping_present: self.has_qualification,
            evidence_present: self.has_qualification,
            read_revision_present: true,
        }
    }
}

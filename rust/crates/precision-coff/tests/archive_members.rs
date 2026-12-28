//! Physical archive positions, hidden metadata, repeated names and missing thin backing.

use precision_binary_model::{ByteCount, FileOffset};
use precision_coff::{
    CoffArchive, CoffArchiveBacking, CoffArchiveMemberKind, CoffArchiveReadError,
};
use precision_pass_host::{PassBudget, PassContext};
use precision_resource_bounds::ResourceBounds;

fn context(bounds: ResourceBounds) -> PassContext {
    precision_fixtures::checked_pass_context(&bounds, CoffArchive::resource_declarations())
}

fn header(name: &str, size: usize) -> Vec<u8> {
    format!(
        "{name:<16}{:<12}{:<6}{:<6}{:<8}{size:<10}`\n",
        "0", "0", "0", "100644"
    )
    .into_bytes()
}

fn append(bytes: &mut Vec<u8>, name: &str, payload: &[u8]) {
    bytes.extend(header(name, payload.len()));
    bytes.extend_from_slice(payload);
    if !payload.len().is_multiple_of(2) {
        bytes.push(b'\n');
    }
}

fn coff_archive() -> Vec<u8> {
    let mut bytes = object::archive::MAGIC.to_vec();
    append(&mut bytes, "/", &[0; 4]);
    append(&mut bytes, "/", &[0; 8]);
    append(&mut bytes, "//", b"duplicate long.obj\0");
    append(&mut bytes, "/0", b"abc");
    append(&mut bytes, "/0", b"abc");
    bytes
}

#[test]
fn both_linker_tables_and_long_names_remain_physical_members() {
    let bytes = coff_archive();
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    assert_eq!(archive.format(), object::read::archive::ArchiveKind::Coff);
    assert_eq!(archive.size().get(), bytes.len() as u64);
    let mut members = archive.members();
    for (ordinal, expected_offset) in [(0, 8), (1, 72), (2, 140)] {
        let member = members.next_member(&mut budget).unwrap().unwrap();
        assert_eq!(member.ordinal, ordinal);
        assert_eq!(member.header_offset, FileOffset::new(expected_offset));
        assert_eq!(member.kind, CoffArchiveMemberKind::Metadata);
        assert_eq!(member.name, None);
        assert_eq!(member.archive_identity, archive.identity());
    }
    let first = members.next_member(&mut budget).unwrap().unwrap();
    let second = members.next_member(&mut budget).unwrap().unwrap();
    assert_eq!(first.name, Some(b"duplicate long.obj".as_slice()));
    assert_eq!(first.name, second.name);
    assert_eq!(first.ordinal, 3);
    assert_eq!(second.ordinal, 4);
    assert_ne!(first.header_offset, second.header_offset);
    let CoffArchiveBacking::Backed {
        bytes: first_bytes,
        identity: first_identity,
        ..
    } = first.backing
    else {
        panic!("original payload must be backed")
    };
    let CoffArchiveBacking::Backed {
        bytes: second_bytes,
        identity: second_identity,
        ..
    } = second.backing
    else {
        panic!("original payload must be backed")
    };
    assert_eq!(first_bytes, b"abc");
    assert_eq!(second_bytes, first_bytes);
    assert_eq!(second_identity, first_identity);
    assert!(members.next_member(&mut budget).unwrap().is_none());
}

#[test]
fn thin_external_members_are_not_empty_backed_payloads() {
    let mut bytes = object::archive::THIN_MAGIC.to_vec();
    append(&mut bytes, "//", b"../../outside.obj/\n");
    bytes.extend(header("/0", 123));
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    let mut members = archive.members();
    assert_eq!(
        members.next_member(&mut budget).unwrap().unwrap().kind,
        CoffArchiveMemberKind::Metadata
    );
    let external = members.next_member(&mut budget).unwrap().unwrap();
    assert_eq!(external.name, Some(b"../../outside.obj".as_slice()));
    assert_eq!(external.declared_size, ByteCount::new(123));
    assert!(matches!(external.backing, CoffArchiveBacking::Missing { size } if size.get() == 123));
    assert!(members.next_member(&mut budget).unwrap().is_none());
}

#[test]
fn bsd_embedded_names_preserve_original_header_and_payload_offsets() {
    let name = b"same named.obj";
    let mut payload = name.to_vec();
    payload.extend_from_slice(b"abc");
    let mut bytes = object::archive::MAGIC.to_vec();
    append(&mut bytes, &format!("#1/{}", name.len()), &payload);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    let member = archive.members().next_member(&mut budget).unwrap().unwrap();
    assert_eq!(member.name, Some(name.as_slice()));
    assert_eq!(member.header_offset.get(), 8);
    assert_eq!(member.declared_size.get(), 17);
    let CoffArchiveBacking::Backed { offset, bytes, .. } = member.backing else {
        panic!("embedded-name payload must be backed")
    };
    assert_eq!(offset.get(), 82);
    assert_eq!(bytes, b"abc");
}

#[test]
fn odd_payload_requires_a_backed_alignment_byte() {
    let mut bytes = object::archive::MAGIC.to_vec();
    bytes.extend(header("odd.obj/", 3));
    bytes.extend_from_slice(b"abc");
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    assert!(
        matches!(archive.members().next_member(&mut budget), Err(CoffArchiveReadError::MissingPadding { offset }) if offset.get() == 8)
    );
}

#[test]
fn truncated_payloads_fail_before_member_cursor_advancement() {
    let mut bytes = object::archive::MAGIC.to_vec();
    bytes.extend(header("cut.obj/", 10));
    bytes.extend_from_slice(b"abc");
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    let mut members = archive.members();
    for _ in 0..2 {
        assert!(
            matches!(members.next_member(&mut budget), Err(CoffArchiveReadError::PayloadBacking { offset, size }) if offset.get() == 8 && size.get() == 10)
        );
    }
}

#[test]
fn a_backed_empty_member_is_distinct_from_missing_backing() {
    let mut bytes = object::archive::MAGIC.to_vec();
    append(&mut bytes, "empty.obj/", &[]);
    let ctx = context(ResourceBounds::default());
    let mut budget = PassBudget::new(&ctx);
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    let member = archive.members().next_member(&mut budget).unwrap().unwrap();
    assert!(matches!(
        member.backing,
        CoffArchiveBacking::Backed { bytes: [], .. }
    ));
}

#[test]
fn original_archive_bounds_and_prior_consumption_are_not_restarted() {
    let bytes = coff_archive();
    let ctx = context(ResourceBounds::builder().entry_count(2).build());
    let mut budget = PassBudget::new(&ctx);
    budget.charge::<u8>(0).unwrap();
    let archive = CoffArchive::parse(&bytes, &mut budget).unwrap();
    assert!(matches!(
        archive.members().next_member(&mut budget),
        Err(CoffArchiveReadError::Stopped(_))
    ));
    let ctx = context(ResourceBounds::builder().pass_time_budget_ms(0).build());
    assert!(matches!(
        CoffArchive::parse(&bytes, &mut PassBudget::new(&ctx)),
        Err(CoffArchiveReadError::Stopped(_))
    ));
}

//! The command line model: one subcommand per operation, one argument per field of its request.

use precision_contract_projection::{
    ArgumentKind, Cardinality, CliArgument, CliModel, CliModelError, DescriptorModel, EffectClass,
    SchemaProjector, SourceInfo,
};

use crate::support::{FIXTURE_FILE, fixture_model, fixture_sources, fixture_with_header};

const COMMANDS_BODY: &str = r#"
enum Mode {
  MODE_UNSPECIFIED = 0;
  MODE_FAST = 1;
  MODE_SLOW = 2;
}

message Detail { string text = 1; }

message Node {
  string label = 1;
  Node child = 2;
}

// Reads a range of bytes.
message ReadRequest {
  // First address of the range.
  uint64 start_address = 1;
  uint32 length = 2;
  int32 delta = 3;
  int64 offset = 4;
  string project_name = 5;
  bytes pattern = 6;
  bool include_padding = 7;
  float weight = 8;
  double ratio = 9;
  Mode mode = 10;
  Detail detail = 11;
  repeated string tags = 12;
  map<uint32, Mode> modes = 13;
  optional string label = 14;
  oneof selector {
    string symbol = 15;
    uint64 section_index = 16;
  }
  Node node = 17;
}

message ReadResponse { bytes data = 1; }

message EmptyRequest {}

service FixtureService {
  // Reads bytes from the loaded image.
  rpc ReadBytes(ReadRequest) returns (ReadResponse) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "read-bytes"
      mcp: MCP_EXPOSURE_TOOL
    };
  }

  rpc Rename(EmptyRequest) returns (ReadResponse) {
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_WRITE
      cli_name: "rename"
      mcp: MCP_EXPOSURE_NONE
      long_running: true
    };
  }
}
"#;

fn cli_model() -> CliModel {
    CliModel::of(&fixture_model(&fixture_with_header(COMMANDS_BODY))).unwrap()
}

#[test]
fn an_unpaged_command_carries_its_optional_response_budget_descriptor() {
    let source = COMMANDS_BODY.replacen(
        "message EmptyRequest {}",
        "message EmptyRequest { optional uint64 max_response_bytes = 1 [json_name = \"replyCapacity\"]; }",
        1,
    );
    let model = CliModel::of(&fixture_model(&fixture_with_header(&source))).unwrap();
    let command = model.command("rename").unwrap();
    assert!(!command.paged());
    let field = command.response_budget().unwrap();
    assert_eq!(field.proto_name(), "max_response_bytes");
    assert_eq!(field.json_name(), "replyCapacity");
    assert!(
        model
            .command("read-bytes")
            .unwrap()
            .response_budget()
            .is_none()
    );
}

#[test]
fn there_is_one_command_per_operation_in_declaration_order() {
    let model = cli_model();

    let names: Vec<&str> = model
        .commands()
        .iter()
        .map(precision_contract_projection::CliCommand::name)
        .collect();
    assert_eq!(names, ["read-bytes", "rename"]);
    assert!(model.command("rename").is_some());
    assert!(model.command("missing").is_none());
}

#[test]
fn a_command_carries_its_operation_its_effect_and_its_summary() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();
    let rename = model.command("rename").unwrap();

    assert_eq!(read.operation(), "fixture.v1.FixtureService.ReadBytes");
    assert_eq!(read.effect(), EffectClass::Read);
    assert_eq!(read.summary(), Some("Reads bytes from the loaded image."));
    assert!(!read.long_running());
    assert_eq!(rename.effect(), EffectClass::Write);
    assert_eq!(rename.summary(), None);
    assert!(rename.long_running());
}

#[test]
fn an_argument_is_named_in_kebab_case_and_keeps_its_field_and_json_names() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    let argument = &read.arguments()[0];
    assert_eq!(argument.name(), "start-address");
    assert_eq!(argument.field(), "start_address");
    assert_eq!(argument.json_name(), "startAddress");
    assert_eq!(argument.description(), Some("First address of the range."));
}

#[test]
fn each_scalar_kind_has_its_argument_kind() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    let kinds: Vec<(&str, &ArgumentKind)> = read
        .arguments()
        .iter()
        .take(9)
        .map(|argument| (argument.field(), argument.kind()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("start_address", &ArgumentKind::Unsigned64),
            ("length", &ArgumentKind::Unsigned32),
            ("delta", &ArgumentKind::Signed32),
            ("offset", &ArgumentKind::Signed64),
            ("project_name", &ArgumentKind::Text),
            ("pattern", &ArgumentKind::Bytes),
            ("include_padding", &ArgumentKind::Boolean),
            ("weight", &ArgumentKind::Float),
            ("ratio", &ArgumentKind::Double),
        ]
    );
}

#[test]
fn an_enum_lists_its_values_and_a_message_names_its_type() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    assert_eq!(
        read.arguments()[9].kind(),
        &ArgumentKind::Enumeration(vec![
            "MODE_UNSPECIFIED".to_owned(),
            "MODE_FAST".to_owned(),
            "MODE_SLOW".to_owned()
        ])
    );
    assert_eq!(
        read.arguments()[10].kind(),
        &ArgumentKind::Message("fixture.v1.Detail".to_owned())
    );
}

#[test]
fn the_cardinality_follows_the_shape_of_the_field() {
    let model = cli_model();
    let arguments = model.command("read-bytes").unwrap().arguments();

    assert_eq!(arguments[0].cardinality(), &Cardinality::Single);
    assert_eq!(arguments[10].cardinality(), &Cardinality::Optional);
    assert_eq!(arguments[11].cardinality(), &Cardinality::Repeated);
    assert_eq!(
        arguments[12].cardinality(),
        &Cardinality::Map {
            key: ArgumentKind::Unsigned32
        }
    );
    assert!(matches!(arguments[12].kind(), ArgumentKind::Enumeration(_)));
    assert_eq!(arguments[13].cardinality(), &Cardinality::Optional);
}

#[test]
fn the_members_of_a_oneof_share_an_exclusive_group_and_an_optional_does_not() {
    let model = cli_model();
    let arguments = model.command("read-bytes").unwrap().arguments();

    assert_eq!(arguments[14].exclusive_group(), Some("selector"));
    assert_eq!(arguments[15].exclusive_group(), Some("selector"));
    assert_eq!(arguments[13].exclusive_group(), None);
    assert_eq!(arguments[0].exclusive_group(), None);
    assert!(!arguments[14].exclusive_group_required());
    assert!(!arguments[13].exclusive_group_required());
}

#[test]
fn required_selection_and_containing_message_presence_follow_descriptor_options() {
    let descriptors = fixture_model(&fixture_with_header(
        r#"
message Choice {
  oneof selected {
    option (buf.validate.oneof).required = true;
    bool flag = 1;
    uint64 number = 2;
  }
  optional bool optional_flag = 3;
}
message Request {
  Choice required_choice = 1 [(buf.validate.field).required = true];
  Choice optional_choice = 2;
}
service FixtureService {
  rpc Select(Request) returns (Request) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "select"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#,
    ));
    let choice = descriptors.message("fixture.v1.Choice").unwrap();
    for oneof in choice.oneofs() {
        assert_eq!(
            descriptors.oneof_required(oneof, oneof.name()).unwrap(),
            !oneof.is_synthetic()
        );
    }
    let model = CliModel::of(&descriptors).unwrap();
    let arguments = model.command("select").unwrap().arguments();
    assert!(arguments[0].message_required());
    assert!(!arguments[1].message_required());
    for containing in arguments {
        let fields = containing.members();
        for alternative in &fields[..2] {
            assert_eq!(alternative.exclusive_group(), Some("selected"));
            assert!(alternative.exclusive_group_required());
            assert_eq!(alternative.cardinality(), &Cardinality::Optional);
        }
        assert_eq!(fields[2].exclusive_group(), None);
        assert!(!fields[2].exclusive_group_required());
        assert!(!fields[2].message_required());
    }
}

#[test]
fn a_request_without_field_gives_a_command_without_argument() {
    let model = cli_model();

    assert_eq!(model.command("rename").unwrap().arguments().len(), 0);
}

#[test]
fn a_command_carries_the_schemas_the_projection_publishes() {
    let descriptors = fixture_model(&fixture_with_header(COMMANDS_BODY));
    let model = CliModel::of(&descriptors).unwrap();
    let projector = SchemaProjector::new(&descriptors);
    let read = model.command("read-bytes").unwrap();

    assert_eq!(
        read.input_schema(),
        &projector.message_schema("fixture.v1.ReadRequest").unwrap()
    );
    assert_eq!(
        read.output_schema(),
        &projector.message_schema("fixture.v1.ReadResponse").unwrap()
    );
}

#[test]
fn a_method_without_options_has_no_command() {
    let descriptors = fixture_model(&fixture_with_header(
        "message Request {}\nservice FixtureService { rpc Bare(Request) returns (Request); }",
    ));

    let refused = CliModel::of(&descriptors);

    assert!(matches!(
        refused,
        Err(CliModelError::MethodWithoutOptions { method })
            if method == "fixture.v1.FixtureService.Bare"
    ));
}

#[test]
fn a_set_compiled_without_comments_gives_commands_without_summaries() {
    let compiled = fixture_sources(&fixture_with_header(COMMANDS_BODY))
        .compile(&[FIXTURE_FILE], SourceInfo::Drop)
        .unwrap();
    let model = CliModel::of(&DescriptorModel::from_bytes(compiled.bytes()).unwrap()).unwrap();

    let read = model.command("read-bytes").unwrap();
    assert_eq!(read.summary(), None);
    assert_eq!(read.arguments()[0].description(), None);
}

#[test]
fn a_message_argument_carries_the_arguments_of_its_own_fields() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    let detail = read
        .arguments()
        .iter()
        .find(|argument| argument.field() == "detail")
        .unwrap();

    let members: Vec<&str> = detail.members().iter().map(CliArgument::field).collect();
    assert_eq!(members, ["text"]);
    assert_eq!(detail.members()[0].kind(), &ArgumentKind::Text);
}

#[test]
fn a_scalar_argument_has_no_members() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    assert_eq!(read.arguments()[0].members().len(), 0);
}

#[test]
fn a_message_nested_in_itself_is_expanded_once() {
    let model = cli_model();
    let read = model.command("read-bytes").unwrap();

    let node = read
        .arguments()
        .iter()
        .find(|argument| argument.field() == "node")
        .unwrap();

    let members: Vec<&str> = node.members().iter().map(CliArgument::field).collect();
    assert_eq!(members, ["label", "child"]);
    assert_eq!(node.members()[1].members().len(), 0);
}

const PAGED_BODY: &str = r#"
message PageRequest {
  int32 page_size = 1;
  string page_token = 2;
  optional uint64 max_page_bytes = 3;
}

message PageResponse {
  repeated string items = 1;
  string next_page_token = 2;
}

message PlainRequest { string name = 1; }

service PagedService {
  rpc ListItems(PageRequest) returns (PageResponse) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "list-items"
      mcp: MCP_EXPOSURE_TOOL
    };
  }

  rpc Plain(PlainRequest) returns (PageResponse) {
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "plain"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#;

#[test]
fn a_method_pages_when_its_request_has_page_size_and_page_token_and_its_response_a_next_page_token()
{
    let model = CliModel::of(&fixture_model(&fixture_with_header(PAGED_BODY))).unwrap();

    assert!(model.command("list-items").unwrap().paged());
    assert!(
        !model.command("plain").unwrap().paged(),
        "a response with a next page token does not page without the request's page size"
    );
}

/// Canonical hexadecimal identity used by resolution request fixtures.
pub(super) const IDENTITY: &str =
    "1111111111111111111111111111111111111111111111111111111111111111";

/// Independent repeated-message payload for a selected policy branch.
pub(super) const RANKING: &str = r#"{"source":"SOURCE_CLASS_FOREIGN_IMPORT"}"#;

/// Descriptor fixture for independent message-instance choices and opaque JSON leaves.
pub(super) const SELECTION_SOURCE: &str = r#"
syntax = "proto3";
package selection.fixture;
import "buf/validate/validate.proto";
import "precision/registry/v1/registry.proto";
message Empty {}
message Detail { string name = 1; bool enabled = 2; }
message Node { string label = 1; Node child = 2; }
message Choice {
  oneof selection {
    option (buf.validate.oneof).required = true;
    bool boolean = 1;
    uint64 number = 2;
    Detail detail = 3;
    Empty empty = 4;
    Node recursive = 5;
  }
  string note = 6;
  optional bool present = 7;
  repeated Node repeated = 8;
  map<string, Node> mapped = 9;
}
message RequiredHolder {
  Choice inner = 1 [(buf.validate.field).required = true];
  string annotation = 2;
}
message Request {
  Choice first = 1;
  Choice second = 2;
  RequiredHolder holder = 3;
  oneof optional_selection { string option = 4; uint64 alternate = 5; }
}
service FixtureService {
  rpc Probe(Request) returns (Empty) {
    option idempotency_level = NO_SIDE_EFFECTS;
    option (precision.registry.v1.operation) = {
      effect: EFFECT_CLASS_READ
      cli_name: "oneof-probe"
      mcp: MCP_EXPOSURE_TOOL
    };
  }
}
"#;

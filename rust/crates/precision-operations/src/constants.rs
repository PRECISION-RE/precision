//! Names the operations use.

/// File, in the local state of the project, that remembers where each input was loaded from.
pub const INPUT_LOCATIONS_FILE_NAME: &str = "inputs.json";

/// File, in the local state of the project, that names the passes running at this moment.
pub const IN_FLIGHT_FILE_NAME: &str = "in-flight.json";

/// Name of the producer recorded in the claims the operations make.
pub const PRODUCER_NAME: &str = "precision-operations";

/// Version of the producer recorded in operation decisions.
pub const PRODUCER_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use precision_loader::LOAD_PASS_NAME;

/// Name of the pass that reads the original bytes of an input.
pub const READ_INPUT_PASS_NAME: &str = "read-input";

/// Name of the pass that admits and prepares an exact native recipe.
pub const NATIVE_RECIPE_PASS_NAME: &str = "prepare-native-recipe";

/// Name of the pass that compares the two decoders.
pub const COMPARE_DECODERS_PASS_NAME: &str = "compare-decoders";

/// Most entries of the journal read in one request while looking for the change to undo or redo.
pub const JOURNAL_PAGE: usize = 1024;

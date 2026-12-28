//! Loading a generated PE image through bounded headers and directories.

use std::hint::black_box;

use criterion::Criterion;
use precision_fixtures::repeated_code_image;
use precision_loader::Loader;
use precision_loader_object::ObjectLoader;
use precision_resource_bounds::ResourceBounds;

fn main() {
    let bytes = repeated_code_image();
    let bounds = ResourceBounds::default();
    let mut criterion = Criterion::default().configure_from_args();
    criterion.bench_function("load_generated_image", |bencher| {
        bencher.iter(|| {
            let loaded = ObjectLoader.load(black_box(&bytes), &bounds);
            assert!(
                loaded.is_ok(),
                "loader benchmark failed: {:?}",
                loaded.as_ref().err()
            );
            black_box(loaded)
        });
    });
    criterion.final_summary();
}

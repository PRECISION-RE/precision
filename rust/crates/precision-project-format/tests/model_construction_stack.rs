//! Native stack of the constructed model recursion: nine derived constructed levels around a leaf whose construction
//! records the stack it runs on. The leaf is reached only through the levels' member passes, so its distance from the
//! entry measures the recursion the schema graph imposes, level by level.

#![forbid(unsafe_code)]

use std::convert::Infallible;
use std::ops::ControlFlow;

#[path = "support/gate_stack.rs"]
mod gate_stack;

use gate_stack::{calibrated_gate_stack, on_calibrated_stack, stack_address};
use precision_project_format::SourceDocument;
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::ScopedMemory;
use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, ModelVisitor, Projection,
    SourceConstruction, SourceModel, SourceNode,
};
use precision_wire_model_derive::{WireModel, WireSource};
use serde::{Deserialize, Serialize};

/// Constructed levels above the leaf in the deep fixture.
const LEVELS: usize = 9;

// Stack address the leaf construction observed on this thread, the lowest so far.
thread_local! {
    static LEAF_CONSTRUCTION: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

fn observe_leaf() {
    let here = stack_address();
    LEAF_CONSTRUCTION.with(|deepest| deepest.set(deepest.get().min(here)));
}

/// The leaf of the schema graph: a count whose construction records the stack it runs on.
#[derive(Debug, PartialEq, Serialize, Deserialize, WireModel)]
#[wire(view = ProbeView)]
struct Probe(u32);

impl SourceModel for Probe {
    type Error = <u32 as SourceModel>::Error;

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <u32 as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let ControlFlow::Continue(value) =
            <Self as SourceConstruction>::construct_direct(operation, source)?
        else {
            return Ok(Projection::Stopped);
        };
        Ok(visitor(&value).into())
    }
}

impl SourceConstruction for Probe {
    type Value = Self;

    fn construct_direct(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        observe_leaf();
        <u32 as SourceConstruction>::construct_direct(operation, source)
            .map(|flow| flow.map_continue(Probe))
    }
}

impl BufferedSourceModel for Probe {
    type Error = <u32 as SourceModel>::Error;

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(operation, source.node(), visitor)
    }
}

impl BufferedSourceConstruction for Probe {
    type Value = Self;

    fn construct_buffered(
        operation: &::precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, Self::Error> {
        <Self as SourceConstruction>::construct_direct(operation, source.node())
    }
}

macro_rules! constructed_level {
    ($name:ident, $view:ident, $error:ident, $buffered_error:ident, $inner:ty) => {
        #[derive(Debug, PartialEq, Serialize, Deserialize, WireModel, WireSource)]
        #[wire(view = $view)]
        #[wire_source(error = $error, constructed, buffered_error = $buffered_error)]
        struct $name {
            inner: $inner,
        }
    };
}

constructed_level!(Level1, Level1View, Level1Error, Level1BufferedError, Probe);
constructed_level!(Level2, Level2View, Level2Error, Level2BufferedError, Level1);
constructed_level!(Level3, Level3View, Level3Error, Level3BufferedError, Level2);
constructed_level!(Level4, Level4View, Level4Error, Level4BufferedError, Level3);
constructed_level!(Level5, Level5View, Level5Error, Level5BufferedError, Level4);
constructed_level!(Level6, Level6View, Level6Error, Level6BufferedError, Level5);
constructed_level!(Level7, Level7View, Level7Error, Level7BufferedError, Level6);
constructed_level!(Level8, Level8View, Level8Error, Level8BufferedError, Level7);
constructed_level!(Level9, Level9View, Level9Error, Level9BufferedError, Level8);

/// `levels` objects around the leaf number, as stored bytes.
fn nested(levels: usize) -> Vec<u8> {
    let mut text = Vec::new();
    for _ in 0..levels {
        text.extend_from_slice(b"{\"inner\":");
    }
    text.extend_from_slice(b"7");
    text.extend(std::iter::repeat_n(b'}', levels));
    text
}

/// The native stack from entry to the leaf's construction, after one projection of `levels` nested objects.
fn leaf_distance(levels: usize) -> Option<usize> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let text = nested(levels);
    let entry = stack_address();
    LEAF_CONSTRUCTION.with(|deepest| deepest.set(usize::MAX));
    let document = SourceDocument::parse(&text, &memory).ok()?;
    let constructed = if levels == 1 {
        document
            .with_model::<Level1, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .is_ok()
    } else {
        document
            .with_model::<Level9, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .is_ok()
    };
    if !constructed {
        return None;
    }
    let deepest = LEAF_CONSTRUCTION.with(std::cell::Cell::get);
    (deepest != usize::MAX).then(|| entry.saturating_sub(deepest))
}

#[test]
fn the_leaf_of_the_deepest_schema_path_constructs_within_the_recursion_it_imposes() {
    on_calibrated_stack(
        "the_leaf_of_the_deepest_schema_path_constructs_within_the_recursion_it_imposes",
        || {
            let shallow = leaf_distance(1).expect("the one-level document constructs");
            let deep = leaf_distance(LEVELS).expect("the nine-level document constructs");
            assert!(
                deep >= shallow,
                "more levels never reach the leaf with less stack"
            );
            assert!(
                fits_the_gate_stack(deep),
                "nine constructed levels reach the leaf within the gate stack once scaled to the deepest root"
            );
            eprintln!("MODEL leaf distance: one level {shallow}, nine levels {deep}");
        },
    );
}

/// Levels of the deepest stored root (the stored claim) in the gate of `stored_roots_stack_gate`.
const DEEPEST_ROOT_LEVELS: usize = 12;

/// Tripwire, not a proof: the distance the nine constructed levels spend, scaled to the levels of the deepest
/// stored root, must fit the gate stack. The proof is the completed run of that gate; this catches a per-level cost
/// that grows before the gate does.
fn fits_the_gate_stack(distance: usize) -> bool {
    distance.saturating_mul(DEEPEST_ROOT_LEVELS) / LEVELS < calibrated_gate_stack()
}

thread_local! {
    /// Lowest stack address the leaf's drop reached on this thread, the nested drop glue of the levels above it.
    static LEAF_DROP: std::cell::Cell<usize> = const { std::cell::Cell::new(usize::MAX) };
}

impl Drop for Probe {
    fn drop(&mut self) {
        let here = stack_address();
        LEAF_DROP.with(|deepest| deepest.set(deepest.get().min(here)));
    }
}

/// The native stack from entry to the leaf's drop, after one projection of `levels` nested objects.
fn leaf_drop_distance(levels: usize) -> Option<usize> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let text = nested(levels);
    let entry = stack_address();
    LEAF_DROP.with(|deepest| deepest.set(usize::MAX));
    let document = SourceDocument::parse(&text, &memory).ok()?;
    let constructed = if levels == 1 {
        document
            .with_model::<Level1, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .is_ok()
    } else {
        document
            .with_model::<Level9, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
            .is_ok()
    };
    if !constructed {
        return None;
    }
    let deepest = LEAF_DROP.with(std::cell::Cell::get);
    (deepest != usize::MAX).then(|| entry.saturating_sub(deepest))
}

#[test]
fn the_nested_drop_of_the_deepest_schema_path_stays_within_the_gate_stack() {
    on_calibrated_stack(
        "the_nested_drop_of_the_deepest_schema_path_stays_within_the_gate_stack",
        || {
            let drop = leaf_drop_distance(LEVELS).expect("the nine-level value is dropped");
            assert!(
                fits_the_gate_stack(drop),
                "the nested drop glue of nine levels stays within the gate stack once scaled to the deepest root"
            );
            eprintln!("MODEL drop distance: nine levels {drop}");
        },
    );
}

/// `levels` objects around `leaf`, as stored bytes.
fn nested_with_leaf(levels: usize, leaf: &[u8]) -> Vec<u8> {
    let mut text = Vec::new();
    for _ in 0..levels {
        text.extend_from_slice(b"{\"inner\":");
    }
    text.extend_from_slice(leaf);
    text.extend(std::iter::repeat_n(b'}', levels));
    text
}

/// The native stack from entry to the leaf's construction, and whether the document was refused, for nine levels
/// whose leaf refuses its value.
fn refused_leaf_distance(levels: usize) -> Option<(usize, bool)> {
    let bounds = ResourceBounds::default();
    let memory = ScopedMemory::new(&bounds);
    let text = nested_with_leaf(levels, b"\"not a number\"");
    let entry = stack_address();
    LEAF_CONSTRUCTION.with(|deepest| deepest.set(usize::MAX));
    let document = SourceDocument::parse(&text, &memory).ok()?;
    let refused = document
        .with_model::<Level9, Infallible>(&mut |_| Ok(ControlFlow::Continue(())))
        .is_err();
    let deepest = LEAF_CONSTRUCTION.with(std::cell::Cell::get);
    (deepest != usize::MAX).then(|| (entry.saturating_sub(deepest), refused))
}

#[test]
fn the_refusal_inside_the_deepest_model_recursion_stays_within_the_gate_stack() {
    on_calibrated_stack(
        "the_refusal_inside_the_deepest_model_recursion_stays_within_the_gate_stack",
        || {
            let success = leaf_distance(LEVELS).expect("the nine-level value constructs");
            let (refusal, refused) =
                refused_leaf_distance(LEVELS).expect("the nine-level refusal reaches the leaf");
            assert!(refused, "the leaf's refusal propagates to the document");
            assert!(
                fits_the_gate_stack(refusal),
                "the refusal inside nine levels stays within the gate stack once scaled to the deepest root"
            );
            assert!(
                refusal <= success,
                "the refusal reaches the leaf no deeper than the successful construction"
            );
            eprintln!("MODEL refusal distance: nine levels {refusal}");
        },
    );
}

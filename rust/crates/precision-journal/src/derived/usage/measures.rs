use precision_resource_bounds::{ResourceBound, ResourceBounds};

use super::super::accounting::add;
use super::super::{CatalogFigure, CatalogRefusal, DerivedError};

/// The figures of the catalogue the writer reads, for the admission of an optional write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Measures {
    /// `N`.
    pub(crate) namespaces: u64,
    /// `B`.
    pub(crate) bytes: u64,
    /// `M`.
    pub(crate) lifecycle: u64,
    /// `E`.
    pub(crate) reserve: u64,
}

impl Measures {
    /// `O = B - M`.
    pub(crate) fn output(&self) -> Result<u64, DerivedError> {
        self.bytes
            .checked_sub(self.lifecycle)
            .ok_or(DerivedError::AccountingOverflow {
                current: self.bytes,
                additional: self.lifecycle,
            })
    }

    /// `W = O + E`.
    fn reserved(&self) -> Result<u64, DerivedError> {
        add(self.output()?, self.reserve)
    }
}

/// Admits an optional write that takes the catalogue from `before` to `after`.
///
/// The ceiling of each dimension is the larger of the configured limit and what the catalogue held before the write,
/// so a store that holds more than the limit allows can shrink or stay, and never grow. Whenever the reserved bytes
/// already exceed the byte limit, the output bytes may not grow either: a smaller lifecycle slot cannot be turned into
/// new output. The count and the bytes are judged apart, so a fall in one buys no growth in the other.
///
/// # Errors
///
/// [`DerivedError::CatalogOverLimit`] naming the figure that grows past its ceiling with the configured limit, the
/// ceiling in force, the figure before and the figure the write would reach.
pub(crate) fn admit_growth(
    bounds: &ResourceBounds,
    before: &Measures,
    after: &Measures,
) -> Result<(), DerivedError> {
    let refuse = |figure, configured_limit, ceiling, before, attempted| {
        Err(DerivedError::CatalogOverLimit(CatalogRefusal {
            figure,
            configured_limit,
            ceiling,
            before,
            attempted,
        }))
    };
    let count_limit = bounds.limit(ResourceBound::DerivedCacheCount);
    let count_ceiling = count_limit.max(before.namespaces);
    if after.namespaces > count_ceiling {
        return refuse(
            CatalogFigure::Namespaces,
            count_limit,
            count_ceiling,
            before.namespaces,
            after.namespaces,
        );
    }
    let byte_limit = bounds.limit(ResourceBound::DerivedCacheSize);
    let reserved_before = before.reserved()?;
    let reserved_after = after.reserved()?;
    let byte_ceiling = byte_limit.max(reserved_before);
    if reserved_after > byte_ceiling {
        return refuse(
            CatalogFigure::ReservedBytes,
            byte_limit,
            byte_ceiling,
            reserved_before,
            reserved_after,
        );
    }
    if reserved_before > byte_limit && after.output()? > before.output()? {
        return refuse(
            CatalogFigure::OutputBytes,
            byte_limit,
            before.output()?,
            before.output()?,
            after.output()?,
        );
    }
    Ok(())
}

/// Checks that a required write moved only the lifecycle bytes: it adds no header and no output byte.
///
/// A required write is never refused by a limit, since the reserve was set aside for it; it is refused when it is not
/// what it says it is.
///
/// # Errors
///
/// [`DerivedError::RequiredWriteGrows`] naming the figure the write grew, and [`DerivedError::AccountingOverflow`] when
/// the lifecycle bytes of a catalogue exceed its bytes, which no honest accounting produces.
pub(crate) fn admit_required(before: &Measures, after: &Measures) -> Result<(), DerivedError> {
    let grows = |figure, before: u64, after: u64| {
        (after > before).then_some(DerivedError::RequiredWriteGrows {
            figure,
            before,
            after,
        })
    };
    let (output_before, output_after) = (before.output()?, after.output()?);
    match grows("namespaces", before.namespaces, after.namespaces)
        .or_else(|| grows("output bytes", output_before, output_after))
    {
        Some(refusal) => Err(refusal),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{CatalogFigure, DerivedError, Measures, admit_growth, admit_required};
    use precision_resource_bounds::ResourceBounds;

    fn limits(count: u64, bytes: u64) -> ResourceBounds {
        ResourceBounds::builder()
            .derived_cache_count(count)
            .derived_cache_size_bytes(bytes)
            .build()
    }

    fn refused_figure(result: &Result<(), DerivedError>) -> Option<CatalogFigure> {
        match result {
            Err(DerivedError::CatalogOverLimit(refusal)) => Some(refusal.figure),
            _ => None,
        }
    }

    fn measures(namespaces: u64, bytes: u64, lifecycle: u64) -> Measures {
        Measures {
            namespaces,
            bytes,
            lifecycle,
            reserve: 0,
        }
    }

    #[test]
    fn a_header_added_while_the_bytes_fall_is_refused_by_the_count_alone() {
        let before = measures(2, 5_000, 20);
        let after = measures(3, 4_000, 20);
        assert_eq!(
            refused_figure(&admit_growth(&limits(2, 100_000), &before, &after)),
            Some(CatalogFigure::Namespaces)
        );
        assert!(admit_growth(&limits(3, 100_000), &before, &after).is_ok());
    }

    #[test]
    fn bytes_added_while_the_count_falls_are_refused_by_the_bytes_alone() {
        let before = measures(3, 5_000, 20);
        let after = measures(2, 6_000, 20);
        assert_eq!(
            refused_figure(&admit_growth(&limits(100, 5_500), &before, &after)),
            Some(CatalogFigure::ReservedBytes)
        );
    }

    #[test]
    fn the_ceiling_is_the_larger_of_the_limit_and_what_the_catalogue_held_before() {
        let held = measures(5, 9_000, 20);
        let limits = limits(2, 100);
        assert!(
            admit_growth(&limits, &held, &measures(5, 9_000, 20)).is_ok(),
            "equal stays"
        );
        assert!(
            admit_growth(&limits, &held, &measures(4, 8_000, 20)).is_ok(),
            "a fall is admitted"
        );
        assert!(
            admit_growth(&limits, &measures(4, 8_000, 20), &measures(5, 9_000, 20)).is_err(),
            "growing back past what it held after the fall is refused: the ceiling follows the figure before the write, never the high water"
        );
        assert!(
            admit_growth(&limits, &held, &measures(6, 9_000, 20)).is_err(),
            "growing past what it held is refused though the limit is below both"
        );
    }

    #[test]
    fn the_output_may_not_grow_while_the_reserved_bytes_exceed_the_limit() {
        let before = Measures {
            namespaces: 1,
            bytes: 1_000,
            lifecycle: 100,
            reserve: 600,
        };
        let lifecycle_falls = Measures {
            namespaces: 1,
            bytes: 1_080,
            lifecycle: 20,
            reserve: 400,
        };
        assert_eq!(
            refused_figure(&admit_growth(&limits(10, 1_200), &before, &lifecycle_falls)),
            Some(CatalogFigure::OutputBytes),
            "a smaller lifecycle slot is not room for new output"
        );
    }

    #[test]
    fn a_required_write_may_move_the_lifecycle_bytes_and_nothing_else() {
        let before = measures(3, 1_000, 30);
        assert!(admit_required(&before, &measures(3, 1_010, 40)).is_ok());
        assert!(admit_required(&before, &measures(3, 990, 20)).is_ok());
        assert!(admit_required(&before, &measures(2, 900, 20)).is_ok());
    }

    #[test]
    fn a_catalogue_whose_lifecycle_bytes_exceed_its_bytes_is_an_accounting_failure_not_a_verdict() {
        let broken = measures(3, 10, 50);
        let sound = measures(3, 1_000, 30);
        for (before, after) in [(&broken, &sound), (&sound, &broken)] {
            assert!(matches!(
                admit_required(before, after),
                Err(DerivedError::AccountingOverflow { .. })
            ));
        }
    }

    #[test]
    fn a_required_write_that_adds_a_header_is_refused() {
        let refused = admit_required(&measures(3, 1_000, 30), &measures(4, 1_000, 30)).unwrap_err();
        assert!(matches!(
            refused,
            DerivedError::RequiredWriteGrows {
                figure: "namespaces",
                before: 3,
                after: 4
            }
        ));
    }

    #[test]
    fn a_required_write_that_adds_output_bytes_is_refused_however_the_lifecycle_bytes_moved() {
        let refused = admit_required(&measures(3, 1_000, 30), &measures(3, 1_010, 30)).unwrap_err();
        assert!(matches!(
            refused,
            DerivedError::RequiredWriteGrows {
                figure: "output bytes",
                ..
            }
        ));
        assert!(admit_required(&measures(3, 1_000, 30), &measures(3, 1_001, 31)).is_ok());
        assert!(admit_required(&measures(3, 1_000, 30), &measures(3, 1_002, 31)).is_err());
    }
}

use precision_static_analysis::StaticAnalysis;

/// Complete native evidence survives serialization without field or cause loss.
///
/// # Errors
///
/// Serialization or decoding of the native report fails.
pub(crate) fn assert_native_report_round_trip(
    report: &StaticAnalysis,
) -> Result<StaticAnalysis, serde_json::Error> {
    let encoded = serde_json::to_vec(report)?;
    let restored: StaticAnalysis = serde_json::from_slice(&encoded)?;
    assert_eq!(serde_json::to_vec(&restored)?, encoded);
    assert_eq!(format!("{restored:?}"), format!("{report:?}"));
    Ok(restored)
}

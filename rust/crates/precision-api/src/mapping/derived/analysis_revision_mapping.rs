use precision_contract::precision::annotation::v1 as wire;

/// Exact canonical, incarnation, derived and selected-view identity.
pub(crate) struct AnalysisRevisionMapping;

impl AnalysisRevisionMapping {
    /// Maximum wire-counter widths with the original fixed-width identities.
    pub(crate) fn completion_capacity(
        revision: precision_journal::AnalysisRevision,
    ) -> precision_journal::AnalysisRevision {
        precision_journal::AnalysisRevision::builder()
            .canonical(precision_journal::Sequence::new(u64::MAX))
            .derived(precision_journal::Sequence::new(u64::MAX))
            .incarnation(revision.incarnation)
            .view(revision.view)
            .build()
    }

    /// Fixed borrowed revision and both scoped hexadecimal buffers.
    pub(crate) const VIEW_WORKSPACE_BYTES: usize = size_of::<wire::AnalysisRevisionView<'_>>()
        + size_of::<(
            [u8; precision_binary_model::SHA256_HEX_CHARS],
            [u8; precision_binary_model::SHA256_HEX_CHARS],
        )>();

    /// Exact revision fields borrowed only during the scoped callback.
    pub(crate) fn with_view<R>(
        revision: precision_journal::AnalysisRevision,
        visitor: impl FnOnce(&wire::AnalysisRevisionView<'_>) -> R,
    ) -> R {
        revision.incarnation.with_hexadecimal_text(|incarnation| {
            revision.view.with_hexadecimal_text(|view| {
                visitor(&wire::AnalysisRevisionView {
                    canonical: revision.canonical.get(),
                    incarnation,
                    derived: revision.derived.get(),
                    view,
                    ..Default::default()
                })
            })
        })
    }

    /// Exact full-width revision with canonical identity admission.
    ///
    /// # Errors
    /// Protocol validation or typed digest parsing refusal.
    pub(crate) fn parse(
        revision: &wire::AnalysisRevision,
    ) -> Result<precision_journal::AnalysisRevision, connectrpc::ConnectError> {
        crate::RequestValidation::check(revision)?;
        let identity = |text: &str| {
            text.parse::<precision_binary_model::InputIdentity>()
                .map_err(|cause| {
                    connectrpc::ConnectError::new(
                        connectrpc::ErrorCode::InvalidArgument,
                        "the analysis revision identity is invalid",
                    )
                    .with_source(cause)
                })
        };
        Ok(precision_journal::AnalysisRevision::builder()
            .canonical(precision_journal::Sequence::new(revision.canonical))
            .incarnation(identity(&revision.incarnation)?)
            .derived(precision_journal::Sequence::new(revision.derived))
            .view(identity(&revision.view)?)
            .build())
    }

    pub(crate) fn revision(
        revision: precision_journal::AnalysisRevision,
    ) -> wire::AnalysisRevision {
        wire::AnalysisRevision {
            canonical: revision.canonical.get(),
            incarnation: revision.incarnation.to_string(),
            derived: revision.derived.get(),
            view: revision.view.to_string(),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use buffa::Message;
    use precision_binary_model::InputIdentity;
    use precision_journal::{AnalysisRevision, Sequence};

    #[test]
    fn scoped_revision_view_matches_the_owned_codec_without_identity_strings() {
        for (canonical, derived) in [(0, 0), (0, u64::MAX), (u64::MAX, 0), (u64::MAX, u64::MAX)] {
            let original = AnalysisRevision::builder()
                .canonical(Sequence::new(canonical))
                .incarnation(InputIdentity::of_content(b"scoped-store"))
                .derived(Sequence::new(derived))
                .view(InputIdentity::of_content(b"scoped-view"))
                .build();
            let owned = AnalysisRevisionMapping::revision(original);
            let capacity = AnalysisRevisionMapping::completion_capacity(original);
            assert_eq!(capacity.canonical.get(), u64::MAX);
            assert_eq!(capacity.derived.get(), u64::MAX);
            assert_eq!(capacity.incarnation, original.incarnation);
            assert_eq!(capacity.view, original.view);
            for codec in [
                connectrpc::CodecFormat::Proto,
                connectrpc::CodecFormat::Json,
            ] {
                let actual = match codec {
                    connectrpc::CodecFormat::Proto => {
                        connectrpc::codec::encode_proto(&owned).unwrap()
                    }
                    connectrpc::CodecFormat::Json => {
                        connectrpc::codec::encode_json(&owned).unwrap()
                    }
                    _ => panic!("a case this test does not drive"),
                };
                let mut cache = buffa::SizeCache::new();
                let allocation = allocation_counter::measure(|| {
                    AnalysisRevisionMapping::with_view(original, |view| {
                        assert_eq!(view.canonical, owned.canonical);
                        assert_eq!(view.derived, owned.derived);
                        assert_eq!(view.incarnation, owned.incarnation);
                        assert_eq!(view.view, owned.view);
                        assert_eq!(
                            view.incarnation.len(),
                            precision_binary_model::SHA256_HEX_CHARS
                        );
                        assert_eq!(view.view.len(), precision_binary_model::SHA256_HEX_CHARS);
                        assert_eq!(
                            crate::mapping::response::ResponseEncoding::new(codec)
                                .view_length(view, &mut cache)
                                .unwrap(),
                            actual.len() as u64,
                        );
                    });
                });
                let scalars = usize::from(canonical != 0) + usize::from(derived != 0);
                let scalars = if matches!(codec, connectrpc::CodecFormat::Json) {
                    scalars as u64
                } else {
                    0
                };
                assert_eq!(allocation.count_total, scalars);
                assert_eq!(
                    allocation.bytes_total,
                    scalars * u64::MAX.to_string().len() as u64
                );
                assert_eq!(
                    allocation.bytes_max,
                    if scalars == 0 {
                        0
                    } else {
                        u64::MAX.to_string().len() as u64
                    }
                );
            }
        }
        assert_eq!(
            AnalysisRevisionMapping::VIEW_WORKSPACE_BYTES,
            size_of::<wire::AnalysisRevisionView<'_>>()
                + 2 * precision_binary_model::SHA256_HEX_CHARS,
        );
    }

    #[test]
    fn exact_revision_keeps_zero_full_counters_and_original_identity_in_both_codecs() {
        for (canonical, derived) in [(0, u64::MAX), (u64::MAX, 0)] {
            let original = AnalysisRevision::builder()
                .canonical(Sequence::new(canonical))
                .incarnation(InputIdentity::of_content(b"original-store"))
                .derived(Sequence::new(derived))
                .view(InputIdentity::of_content(b"original-view"))
                .build();
            let projected = AnalysisRevisionMapping::revision(original);
            assert_eq!(projected.canonical, canonical);
            assert_eq!(projected.derived, derived);
            assert_eq!(projected.incarnation, original.incarnation.to_string());
            assert_eq!(projected.view, original.view.to_string());
            let binary =
                wire::AnalysisRevision::decode_from_slice(&projected.encode_to_vec()).unwrap();
            assert_eq!(binary, projected);
            let json = serde_json::to_string(&projected).unwrap();
            assert_eq!(
                serde_json::from_str::<wire::AnalysisRevision>(&json).unwrap(),
                projected
            );
        }
    }
}

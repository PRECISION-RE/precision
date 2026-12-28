//! The file-image bytes of a function body, read range after range from the object.

use precision_binary_model::StageAddress;

use precision_claims::FunctionBody;

/// The file-image bytes of the body, range after range in its order.
pub(crate) fn body_bytes(
    file: &[u8],
    body: &FunctionBody,
) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let mut content = Vec::new();

    for range in body.ranges() {
        let StageAddress::FileImage(start) = range.start() else {
            return Err("a body names file-image bytes".into());
        };

        let start = usize::try_from(start.get())?;

        let end = usize::try_from(range.end_exclusive())?;

        content.extend_from_slice(
            file.get(start..end)
                .ok_or("a body range lies beyond the object")?,
        );
    }

    Ok(content)
}

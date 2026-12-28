use cargo_metadata::{Message, diagnostic::DiagnosticLevel};

pub(super) fn compiler_messages(stdout: &[u8]) -> Result<Vec<Message>, serde_json::Error> {
    stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| {
            let message = serde_json::from_slice::<Message>(line)?;
            if let Message::CompilerMessage(diagnostic) = &message {
                match diagnostic.message.level {
                    DiagnosticLevel::Error | DiagnosticLevel::Ice => {
                        tracing::error!(%diagnostic, "compiler diagnostic");
                    }
                    DiagnosticLevel::Warning => {
                        tracing::warn!(%diagnostic, "compiler diagnostic");
                    }
                    _ => {
                        tracing::debug!(%diagnostic, "compiler diagnostic");
                    }
                }
            }
            Ok(message)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_native_output_is_not_skipped() {
        assert!(compiler_messages(b"not json\n").unwrap_err().is_syntax());
        assert!(matches!(
            compiler_messages(b"{\"reason\":\"build-finished\",\"success\":true}\n")
                .unwrap()
                .as_slice(),
            [Message::BuildFinished(completed)] if completed.success
        ));
    }
}

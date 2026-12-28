use precision_attribution::AttributionRecord;
use precision_claims::{CommentText, Element, FactKey, FactKind, FactValue, NameRole, SymbolName};
use precision_store::Store;
use precision_version_control::VersionControl;
use std::ops::ControlFlow;

use super::Operations;
use crate::error::OperationError;
use crate::results::{Annotations, ChangeReceipt};

impl<S: Store, V: VersionControl> Operations<S, V> {
    /// Gives the element a name, as a claim attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// The claim is that of a human decision when the record names a human as the origin of the decision, that of a
    /// language model decision otherwise. The primary names the same author gave the element before are retracted,
    /// so a second rename by one author replaces the first; the names other authors gave stay and compete with it.
    ///
    /// # Errors
    ///
    /// [`OperationError::InputNotAnalysed`] when the element belongs to an input the project does not analyse,
    /// [`OperationError::Text`] for a name that is refused, and the errors of the project.
    pub fn rename_function(
        &self,
        element: Element,
        new_name: &str,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let value = FactValue::Name {
            name: SymbolName::new(new_name)?,
            role: NameRole::Primary,
        };
        Self::require_address(element)?;
        self.decide_fact(element, value, who)
    }

    /// Writes a comment on the element, as a claim attributed to `who`.
    /// A nested source stop returns `ControlFlow::Break` without a receipt.
    ///
    /// Comments are all kept: a new comment never replaces another.
    ///
    /// # Errors
    ///
    /// [`OperationError::InputNotAnalysed`] when the element belongs to an input the project does not analyse,
    /// [`OperationError::Text`] for a comment that is refused, and the errors of the project.
    pub fn comment_address(
        &self,
        element: Element,
        text: &str,
        who: &AttributionRecord,
    ) -> Result<ControlFlow<(), ChangeReceipt>, OperationError> {
        if super::projection_entry::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let value = FactValue::Comment {
            text: CommentText::new(text)?,
        };
        Self::require_address(element)?;
        self.decide_fact(element, value, who)
    }

    /// What the project knows about the element after arbitration.
    /// A nested source stop returns `ControlFlow::Break` without annotations.
    ///
    /// # Errors
    ///
    /// The errors of the project when the claims cannot be read.
    pub fn annotations(
        &self,
        element: Element,
    ) -> Result<ControlFlow<(), Annotations>, OperationError> {
        let ControlFlow::Continue(resolution) = self.project.resolution()? else {
            return Ok(ControlFlow::Break(()));
        };
        let fact = |kind| {
            resolution
                .fact(&FactKey::builder().element(element).kind(kind).build())
                .cloned()
        };
        Ok(ControlFlow::Continue(
            Annotations::builder()
                .maybe_name(fact(FactKind::Name))
                .maybe_comments(fact(FactKind::Comment))
                .build(),
        ))
    }
}

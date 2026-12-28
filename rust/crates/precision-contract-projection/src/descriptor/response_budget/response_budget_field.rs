use super::{ResponseBudgetError, ResponseBudgetRequest};
use buffa_descriptor::reflect::{DynamicMessage, ReflectMessageMut, Value};
use buffa_descriptor::{DescriptorPool, MessageIndex};
use std::sync::Arc;

/// Descriptor-owned optional unsigned response-byte offer and its request codec.
#[derive(Debug, Clone)]
pub struct ResponseBudgetField {
    proto_name: String,
    json_name: String,
    request: MessageIndex,
    number: u32,
    pool: Arc<DescriptorPool>,
}

impl PartialEq for ResponseBudgetField {
    fn eq(&self, other: &Self) -> bool {
        self.proto_name == other.proto_name
            && self.json_name == other.json_name
            && self.request == other.request
            && self.number == other.number
            && (Arc::ptr_eq(&self.pool, &other.pool) || self.pool.files() == other.pool.files())
    }
}
impl Eq for ResponseBudgetField {}

impl ResponseBudgetField {
    pub(in crate::descriptor) fn of(
        pool: Arc<DescriptorPool>,
        request: &str,
        field: &buffa_descriptor::FieldDescriptor,
    ) -> Option<Self> {
        Some(Self {
            proto_name: field.name().to_owned(),
            json_name: field.json_name().to_owned(),
            request: pool.message_index(request)?,
            number: field.number(),
            pool,
        })
    }

    /// Original field spelling accepted by `ProtoJSON`.
    #[must_use]
    pub fn proto_name(&self) -> &str {
        &self.proto_name
    }

    /// Canonical JSON field spelling from the actual descriptor.
    #[must_use]
    pub fn json_name(&self) -> &str {
        &self.json_name
    }

    /// Valid typed offer filled or clamped to the client limit; malformed requests remain unchanged.
    ///
    /// # Errors
    /// Original checked descriptor mutation or request encoding failure.
    pub fn with_offer(
        &self,
        body: &str,
        configured: u64,
    ) -> Result<ResponseBudgetRequest, ResponseBudgetError> {
        let Ok(mut message) =
            DynamicMessage::from_json_ignoring_unknown(Arc::clone(&self.pool), self.request, body)
        else {
            return Ok(ResponseBudgetRequest::new(body.to_owned(), None));
        };
        let offered = match message.field_by_number(self.number) {
            Some(Value::U64(offered)) => (*offered).min(configured),
            None => configured,
            _ => return Ok(ResponseBudgetRequest::new(body.to_owned(), None)),
        };
        let descriptor = self.pool.message(self.request);
        let field =
            descriptor
                .field(self.number)
                .ok_or_else(|| ResponseBudgetError::MissingField {
                    message: descriptor.full_name().to_owned(),
                    field: self.proto_name.clone(),
                })?;
        message
            .try_set(field, Value::U64(offered))
            .map_err(ResponseBudgetError::Projection)?;
        Ok(ResponseBudgetRequest::new(
            message.to_json().map_err(ResponseBudgetError::Encoding)?,
            Some(offered),
        ))
    }
}

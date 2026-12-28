use std::sync::atomic::AtomicUsize;

use bytes::Bytes;
use connectrpc::TerminalMetadataWriter;
use http::{HeaderMap, HeaderName, HeaderValue, header};
use precision_pass_host::PassContext;
use precision_resource_bounds::LiveMemoryReservation;

use super::TerminalStorageError;
use super::admitted_bytes::{buffer, requested, reserve};

// http 1.5.0: Pos, Bucket<HeaderValue> and ExtraValue<HeaderValue> on the pinned 64-bit targets.
const POSITION_BYTES: usize = 4;
const ENTRY_BYTES: usize = 104;
const EXTRA_VALUE_BYTES: usize = 72;
// bytes 1.12.1: Shared stores the buffer pointer, capacity and reference count.
const SHARED_NAME_BYTES: usize =
    size_of::<*mut u8>() + size_of::<usize>() + size_of::<AtomicUsize>();

pub(super) fn map_bytes(headers: usize) -> Result<u64, TerminalStorageError> {
    raw_map_bytes(raw_capacity(headers)?)
}

fn raw_capacity(headers: usize) -> Result<usize, TerminalStorageError> {
    headers
        .checked_add(headers / 3)
        .and_then(usize::checked_next_power_of_two)
        .ok_or(TerminalStorageError::Layout)
}

fn raw_map_bytes(raw: usize) -> Result<u64, TerminalStorageError> {
    let indices = raw
        .checked_mul(POSITION_BYTES)
        .ok_or(TerminalStorageError::Layout)?;
    let entries = (raw - raw / 4)
        .checked_mul(ENTRY_BYTES)
        .ok_or(TerminalStorageError::Layout)?;
    requested(
        indices
            .checked_add(entries)
            .ok_or(TerminalStorageError::Layout)?,
    )
}

pub(super) struct Metadata<'a> {
    headers: HeaderMap,
    context: &'a PassContext,
    output: &'a mut LiveMemoryReservation,
    raw: usize,
    extras: usize,
    extra_capacity: usize,
}

impl<'a> Metadata<'a> {
    pub(super) fn new(
        headers: HeaderMap,
        context: &'a PassContext,
        output: &'a mut LiveMemoryReservation,
    ) -> Self {
        // The map reported capacity in entries, exactly raw - raw / 4.
        let raw = headers.capacity().next_power_of_two();
        Self {
            headers,
            context,
            output,
            raw,
            extras: 0,
            extra_capacity: 0,
        }
    }

    fn append(
        &mut self,
        name: impl http::header::IntoHeaderName,
        value: HeaderValue,
    ) -> Result<(), TerminalStorageError> {
        let old_capacity = self.headers.capacity();
        // A yellow hash table may double before even checking whether the name is present.
        // At MAX_SIZE http refuses without an allocation.
        let reserved_growth = if self.raw < 1 << 15
            && (self.headers.keys_len() == old_capacity || self.headers.keys_len() * 5 >= self.raw)
        {
            let next_raw = self.raw * 2;
            self.output.grow(raw_map_bytes(next_raw)?)?;
            Some(next_raw)
        } else {
            None
        };
        self.headers.try_append(name, value)?;
        if let Some(next_raw) = reserved_growth {
            let retired = if self.headers.capacity() == old_capacity {
                next_raw
            } else {
                std::mem::replace(&mut self.raw, next_raw)
            };
            if !self.output.try_shrink(raw_map_bytes(retired)?)? {
                return Err(TerminalStorageError::MissingRegistration);
            }
        }
        Ok(())
    }

    fn value(&mut self, value: &HeaderValue) -> Result<HeaderValue, TerminalStorageError> {
        let mut header = HeaderValue::from_maybe_shared(buffer(
            self.output,
            value.as_bytes().len(),
            |destination| {
                destination.copy_from_slice(value.as_bytes());
                Ok(())
            },
        )?)?;
        header.set_sensitive(value.is_sensitive());
        Ok(header)
    }

    fn namesake(
        &mut self,
        name: &HeaderName,
        value: HeaderValue,
    ) -> Result<(), TerminalStorageError> {
        let old = self.extra_capacity;
        let growth = if self.extras == old {
            // http appends directly to its ExtraValue Vec. Its nonzero element layout uses
            // the pinned RawVec minimum of four elements and then doubles at each full capacity.
            let next = if old == 0 {
                4
            } else {
                old.checked_mul(2).ok_or(TerminalStorageError::Layout)?
            };
            self.output.grow(requested(
                next.checked_mul(EXTRA_VALUE_BYTES)
                    .ok_or(TerminalStorageError::Layout)?,
            )?)?;
            Some(next)
        } else {
            None
        };
        self.append(name, value)?;
        if let Some(next) = growth {
            self.extra_capacity = next;
            self.retire(
                old.checked_mul(EXTRA_VALUE_BYTES)
                    .ok_or(TerminalStorageError::Layout)?,
            )?;
        }
        self.extras += 1;
        Ok(())
    }

    fn retire(&mut self, bytes: usize) -> Result<(), TerminalStorageError> {
        if self.output.try_shrink(requested(bytes)?)? {
            Ok(())
        } else {
            Err(TerminalStorageError::MissingRegistration)
        }
    }

    fn parsed_name(&mut self, bytes: &[u8]) -> Result<(HeaderName, usize), TerminalStorageError> {
        let owned = bytes
            .len()
            .checked_add(SHARED_NAME_BYTES)
            .ok_or(TerminalStorageError::Layout)?;
        self.output.grow(requested(owned)?)?;
        Ok((HeaderName::from_lowercase(bytes)?, owned))
    }

    fn insert(&mut self, name: HeaderName, value: HeaderValue) -> Result<(), TerminalStorageError> {
        // Promote custom names once while the original admission covers both allocations.
        // Cloning response metadata thereafter only shares this backing.
        drop(name.clone());
        self.append(name, value)
    }
}

impl TerminalMetadataWriter for Metadata<'_> {
    type Error = TerminalStorageError;

    fn header(&mut self, name: &HeaderName, value: &HeaderValue) -> Result<(), Self::Error> {
        if self.headers.is_empty() && *name == header::CONTENT_TYPE && value == "application/json" {
            self.append(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )?;
            return Ok(());
        }
        let value = self.value(value)?;
        if self.headers.contains_key(name) {
            return self.namesake(name, value);
        }
        let (parsed, owned) = self.parsed_name(name.as_str().as_bytes())?;
        // Standard header names share the same static table entry. Custom names are copied.
        if parsed.as_str().as_ptr() == name.as_str().as_ptr() {
            self.retire(owned)?;
        }
        self.insert(parsed, value)
    }

    fn trailer(
        &mut self,
        prefix: &str,
        name: &HeaderName,
        value: &HeaderValue,
    ) -> Result<(), Self::Error> {
        // Connect's trailer prefix produces a custom lowercase name.
        let length = prefix
            .len()
            .checked_add(name.as_str().len())
            .ok_or(TerminalStorageError::Layout)?;
        let scratch = reserve(self.context, requested(length)?)?;
        let mut combined = Vec::new();
        combined.try_reserve_exact(length)?;
        combined.extend_from_slice(prefix.as_bytes());
        combined.extend_from_slice(name.as_str().as_bytes());
        let (name, owned) = self.parsed_name(&combined)?;
        drop(combined);
        drop(scratch);
        let value = self.value(value)?;
        if self.headers.contains_key(&name) {
            self.namesake(&name, value)?;
            drop(name);
            self.retire(owned)
        } else {
            self.insert(name, value)
        }
    }

    fn finish(self, body: &Bytes) -> Result<(HeaderMap, Bytes), Self::Error> {
        Ok((self.headers, body.clone()))
    }
}

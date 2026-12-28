use super::constants::{
    COOKIE_OPERAND_OFFSET, COOKIE_XOR, FRAME_PREFIX, GS_COOKIE_STORE, HANDLER_OPERAND_OFFSET,
    HANDLER_PUSH_OPCODE, RECORD_SETUP, REGISTER_AND_RETURN,
};

/// Complete canonical record setup with its optional GS-cookie store.
#[derive(Debug, Clone, Copy)]
pub(super) struct HelperEncoding {
    pub(super) stores_gs_cookie: bool,
    pub(super) registration_offset: usize,
    pub(super) length: usize,
}

impl HelperEncoding {
    pub(super) fn of(bytes: &[u8]) -> Option<Self> {
        if bytes.first().copied()? != HANDLER_PUSH_OPCODE {
            return None;
        }
        let prefix_start = HANDLER_OPERAND_OFFSET + size_of::<u32>();
        if bytes.get(prefix_start..COOKIE_OPERAND_OFFSET)? != FRAME_PREFIX {
            return None;
        }
        let xor_start = COOKIE_OPERAND_OFFSET + size_of::<u32>();
        if bytes.get(xor_start..xor_start + COOKIE_XOR.len())? != COOKIE_XOR {
            return None;
        }
        let optional_start = xor_start + COOKIE_XOR.len();
        let stores_gs_cookie =
            bytes.get(optional_start..optional_start + GS_COOKIE_STORE.len())? == GS_COOKIE_STORE;
        let record_start = optional_start
            + if stores_gs_cookie {
                GS_COOKIE_STORE.len()
            } else {
                0
            };
        let registration_offset = record_start + RECORD_SETUP.len();
        let length = registration_offset + REGISTER_AND_RETURN.len();
        if bytes.get(record_start..registration_offset)? != RECORD_SETUP
            || bytes.get(registration_offset..length)? != REGISTER_AND_RETURN
        {
            return None;
        }
        Some(Self {
            stores_gs_cookie,
            registration_offset,
            length,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::HelperEncoding;

    #[test]
    fn every_short_mapped_span_is_refused_before_operand_access() {
        for stores_gs_cookie in [false, true] {
            let bytes = precision_fixtures::msvc_seh4_helper_image(stores_gs_cookie);
            let length = if stores_gs_cookie { 72 } else { 69 };
            let body = &bytes[0x230..0x230 + length];
            for limit in 0..length {
                assert!(
                    HelperEncoding::of(&body[..limit]).is_none(),
                    "prefix {limit}"
                );
            }
            let encoding = HelperEncoding::of(body).unwrap();
            assert_eq!(encoding.length, length);
            assert_eq!(encoding.stores_gs_cookie, stores_gs_cookie);
        }
    }
}

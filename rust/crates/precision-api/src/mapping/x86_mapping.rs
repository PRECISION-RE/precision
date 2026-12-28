use precision_contract::precision::analysis::v1 as wire;

/// Shared projection of x86 machine identities.
#[derive(Debug)]
pub(super) struct X86Mapping;

impl X86Mapping {
    pub(super) fn parse_abi_register(
        register: buffa::EnumValue<precision_contract::precision::abi::v1::X86GeneralRegister32>,
    ) -> Result<precision_binary_model::X86Register32, connectrpc::ConnectError> {
        use precision_binary_model::X86Register32 as R;
        use precision_contract::precision::abi::v1::X86GeneralRegister32 as W;
        match register.as_known() {
            Some(W::X86_GENERAL_REGISTER32_EAX) => Ok(R::Eax),
            Some(W::X86_GENERAL_REGISTER32_ECX) => Ok(R::Ecx),
            Some(W::X86_GENERAL_REGISTER32_EDX) => Ok(R::Edx),
            Some(W::X86_GENERAL_REGISTER32_EBX) => Ok(R::Ebx),
            Some(W::X86_GENERAL_REGISTER32_ESP) => Ok(R::Esp),
            Some(W::X86_GENERAL_REGISTER32_EBP) => Ok(R::Ebp),
            Some(W::X86_GENERAL_REGISTER32_ESI) => Ok(R::Esi),
            Some(W::X86_GENERAL_REGISTER32_EDI) => Ok(R::Edi),
            Some(W::X86_GENERAL_REGISTER32_UNSPECIFIED) | None => {
                Err(connectrpc::ConnectError::new(
                    connectrpc::ErrorCode::InvalidArgument,
                    "the general register is not declared",
                ))
            }
        }
    }

    pub(super) const fn register(
        register: precision_binary_model::X86Register32,
    ) -> wire::StaticX86Register32 {
        use precision_binary_model::X86Register32 as R;
        use wire::StaticX86Register32 as W;
        match register {
            R::Eax => W::STATIC_X86_REGISTER32_EAX,
            R::Ecx => W::STATIC_X86_REGISTER32_ECX,
            R::Edx => W::STATIC_X86_REGISTER32_EDX,
            R::Ebx => W::STATIC_X86_REGISTER32_EBX,
            R::Esp => W::STATIC_X86_REGISTER32_ESP,
            R::Ebp => W::STATIC_X86_REGISTER32_EBP,
            R::Esi => W::STATIC_X86_REGISTER32_ESI,
            R::Edi => W::STATIC_X86_REGISTER32_EDI,
        }
    }
    pub(super) const fn abi_register(
        register: precision_binary_model::X86Register32,
    ) -> precision_contract::precision::abi::v1::X86GeneralRegister32 {
        use precision_binary_model::X86Register32 as R;
        use precision_contract::precision::abi::v1::X86GeneralRegister32 as W;
        match register {
            R::Eax => W::X86_GENERAL_REGISTER32_EAX,
            R::Ecx => W::X86_GENERAL_REGISTER32_ECX,
            R::Edx => W::X86_GENERAL_REGISTER32_EDX,
            R::Ebx => W::X86_GENERAL_REGISTER32_EBX,
            R::Esp => W::X86_GENERAL_REGISTER32_ESP,
            R::Ebp => W::X86_GENERAL_REGISTER32_EBP,
            R::Esi => W::X86_GENERAL_REGISTER32_ESI,
            R::Edi => W::X86_GENERAL_REGISTER32_EDI,
        }
    }
}

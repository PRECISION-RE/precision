use iced_x86::Register;
use precision_decoder::X86Register32;

pub(crate) fn register32(register: Register) -> Option<X86Register32> {
    Some(match register {
        Register::EAX => X86Register32::Eax,
        Register::ECX => X86Register32::Ecx,
        Register::EDX => X86Register32::Edx,
        Register::EBX => X86Register32::Ebx,
        Register::ESP => X86Register32::Esp,
        Register::EBP => X86Register32::Ebp,
        Register::ESI => X86Register32::Esi,
        Register::EDI => X86Register32::Edi,
        _ => return None,
    })
}

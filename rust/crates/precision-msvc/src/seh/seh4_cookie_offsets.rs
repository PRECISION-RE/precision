use bon::Builder;
use serde::{Deserialize, Serialize};

/// Encoded SEH4 cookie displacements relative to the registered frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Builder, Serialize, Deserialize)]
pub struct Seh4CookieOffsets {
    /// GS cookie displacement; the compiler's -2 sentinel disables this check.
    pub gs_cookie: i32,
    /// Frame-relative address mixed into the GS cookie.
    pub gs_cookie_xor: i32,
    /// EH cookie displacement.
    pub eh_cookie: i32,
    /// Frame-relative address mixed into the EH cookie.
    pub eh_cookie_xor: i32,
}

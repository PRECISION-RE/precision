use syn::ExprPath;

pub(super) fn decimal_adapter_path(adapter: &ExprPath, method_name: &str) -> bool {
    let mut segments = adapter.path.segments.iter();
    match (
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    ) {
        (Some(owner), Some(adapter_name), Some(method), None) => {
            adapter.qself.is_none()
                && adapter.path.leading_colon.is_none()
                && owner.ident == "precision_decimal_integer"
                && adapter_name.ident == "decimal_string"
                && method.ident == method_name
                && [&owner.arguments, &adapter_name.arguments, &method.arguments]
                    .into_iter()
                    .all(|arguments| matches!(arguments, syn::PathArguments::None))
        }
        _ => false,
    }
}

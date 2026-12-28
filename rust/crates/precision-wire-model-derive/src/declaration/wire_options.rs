use syn::{Attribute, Ident};

pub(super) struct WireOptions {
    pub(super) view: Ident,
    pub(super) source: Option<Ident>,
}

impl WireOptions {
    pub(super) fn parse(attributes: &[Attribute]) -> syn::Result<Self> {
        let mut view = None;
        let mut source = None;
        for attribute in attributes {
            if attribute.path().is_ident("wire") {
                attribute.parse_nested_meta(|meta| {
                    let target = if meta.path.is_ident("view") {
                        &mut view
                    } else if meta.path.is_ident("source") {
                        &mut source
                    } else {
                        return Err(meta.error("unsupported wire declaration option"));
                    };
                    if target.is_some() {
                        return Err(meta.error("duplicate wire declaration option"));
                    }
                    *target = Some(meta.value()?.parse()?);
                    Ok(())
                })?;
            }
        }
        Ok(Self {
            view: view.ok_or_else(|| {
                syn::Error::new(
                    proc_macro2::Span::call_site(),
                    "wire(view = ViewName) is required",
                )
            })?,
            source,
        })
    }
}

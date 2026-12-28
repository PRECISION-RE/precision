use serde_derive_internals::ast::{Data, Field, Style};
use serde_derive_internals::attr::TagType;
use syn::{GenericArgument, Generics, Ident, PathArguments, Type, WherePredicate, parse_quote};

fn collect_reference_bounds(ty: &Type, bounds: &mut Vec<WherePredicate>) {
    match ty {
        Type::Reference(reference) => {
            if let Some(lifetime) = &reference.lifetime {
                let element = &reference.elem;
                bounds.push(parse_quote!(#element: #lifetime));
            }
            collect_reference_bounds(&reference.elem, bounds);
        }
        Type::Path(path) => {
            for segment in &path.path.segments {
                if let PathArguments::AngleBracketed(arguments) = &segment.arguments {
                    for argument in &arguments.args {
                        if let GenericArgument::Type(ty) = argument {
                            collect_reference_bounds(ty, bounds);
                        }
                    }
                }
            }
        }
        Type::Tuple(tuple) => {
            for element in &tuple.elems {
                collect_reference_bounds(element, bounds);
            }
        }
        Type::Array(array) => collect_reference_bounds(&array.elem, bounds),
        Type::Slice(slice) => collect_reference_bounds(&slice.elem, bounds),
        Type::Paren(parenthesized) => collect_reference_bounds(&parenthesized.elem, bounds),
        Type::Group(group) => collect_reference_bounds(&group.elem, bounds),
        Type::Ptr(pointer) => collect_reference_bounds(&pointer.elem, bounds),
        _ => {}
    }
}

pub(super) fn implied_reference_bounds(data: &Data<'_>) -> Vec<WherePredicate> {
    let fields: Vec<&Field<'_>> = match data {
        Data::Struct(_, fields) => fields.iter().collect(),
        Data::Enum(variants) => variants
            .iter()
            .flat_map(|variant| variant.fields.iter())
            .collect(),
    };
    let mut bounds = Vec::new();
    for field in fields {
        collect_reference_bounds(&field.original.ty, &mut bounds);
    }
    bounds
}

/// Newtype payloads an internally tagged enum flattens, each needing the object capability.
pub(super) fn flattened_newtype_types<'a>(data: &Data<'a>, tag: &TagType) -> Vec<&'a Type> {
    let (Data::Enum(variants), TagType::Internal { .. }) = (data, tag) else {
        return Vec::new();
    };
    variants
        .iter()
        .filter(|variant| matches!(variant.style, Style::Newtype))
        .flat_map(|variant| variant.fields.iter())
        .filter(|field| !field.attrs.skip_serializing() && field.attrs.serialize_with().is_none())
        .map(|field| &field.original.ty)
        .collect()
}

/// Field types whose projection bodies require a wire capability.
///
/// Skipped fields and fields projected through a `serialize_with` decimal hook need none.
pub(super) fn participating_field_types<'a>(data: &Data<'a>) -> Vec<&'a Type> {
    let fields: Vec<&Field<'a>> = match data {
        Data::Struct(_, fields) => fields.iter().collect(),
        Data::Enum(variants) => variants
            .iter()
            .flat_map(|variant| variant.fields.iter())
            .collect(),
    };
    fields
        .into_iter()
        .filter(|field| !field.attrs.skip_serializing() && field.attrs.serialize_with().is_none())
        .map(|field| &field.original.ty)
        .collect()
}

/// Adds the wire bound on participating field types only, never on type parameters.
///
/// A generic declaration also names its own `Debug` supertrait on the whole type, since
/// `WireValue: Debug` is not implied without a parameter bound.
pub(super) fn projection_generics(
    name: &Ident,
    generics: &Generics,
    participating: &[&Type],
    flattened: &[&Type],
    implied: &[WherePredicate],
) -> Generics {
    let mut projected = generics.clone();
    let (_, arguments, _) = generics.split_for_impl();
    let generic = !generics.params.is_empty();
    let clause = projected.make_where_clause();
    if generic {
        clause
            .predicates
            .push(parse_quote!(#name #arguments: ::core::fmt::Debug));
    }
    for ty in participating {
        clause
            .predicates
            .push(parse_quote!(#ty: ::precision_wire_model::WireValue));
    }
    for ty in flattened {
        clause
            .predicates
            .push(parse_quote!(#ty: ::precision_wire_model::WireObject));
    }
    clause.predicates.extend(implied.iter().cloned());
    projected
}

//! `#[derive(Schema)]`: from a struct's tokens to its `impl Schema`.
//!
//! The work is split in two plain functions over `proc_macro2` tokens, so
//! that both can be tested outside a compiler run: [`parse`] reads the type
//! into a [`Model`], or reports every reason it cannot be derived;
//! [`Model::to_impl`] writes the impl a user would write by hand with
//! `ObjectSchema` and `Definitions::define`.

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::ext::IdentExt;
use syn::{Data, DeriveInput, Fields, GenericArgument, Ident, PathArguments, Type};

use self::serde_attributes::{ContainerAttributes, FieldAttributes};

/// Expands `#[derive(Schema)]` on `input`: the impl, or one
/// `compile_error!` per problem, each pointing at its cause.
pub(crate) fn derive_schema(input: TokenStream) -> TokenStream {
    match parse(input) {
        Ok(model) => model.to_impl(),
        Err(error) => error.to_compile_error(),
    }
}

/// What the derive reads from a struct.
pub(crate) struct Model {
    ident: Ident,
    /// The component name: the struct's name, or its serde `rename`.
    name: String,
    properties: Vec<Property>,
}

/// One field, as the JSON object has it.
struct Property {
    /// The JSON key.
    name: String,
    ty: Type,
    /// False when serde accepts an object without this key: the field is an
    /// `Option`, or has a default.
    required: bool,
}

/// Reads the struct of `input`.
///
/// # Errors
///
/// Every reason the schema cannot be derived, combined into one error, in
/// source order: generic parameters, the shape of the type (an enum, a
/// union, a tuple or unit struct), the struct's `serde` attributes, then
/// each field's.
pub(crate) fn parse(input: TokenStream) -> syn::Result<Model> {
    let input: DeriveInput = syn::parse2(input)?;
    let mut errors = Vec::new();

    if !input.generics.params.is_empty() {
        errors.push(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(Schema)]` does not support generic types: every instance would claim one component name; write the `impl Schema` by hand, with a name per instance",
        ));
    }

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => Some(fields),
            Fields::Unnamed(fields) => {
                errors.push(not_a_named_struct(fields, "tuple structs"));
                None
            }
            Fields::Unit => {
                errors.push(not_a_named_struct(&input.ident, "unit structs"));
                None
            }
        },
        Data::Enum(data) => {
            errors.push(not_a_named_struct(data.enum_token, "enums"));
            None
        }
        Data::Union(data) => {
            errors.push(not_a_named_struct(data.union_token, "unions"));
            None
        }
    };

    let container = ContainerAttributes::read(&input.attrs, &mut errors);

    let mut properties: Vec<Property> = Vec::new();
    for field in fields.iter().flat_map(|fields| &fields.named) {
        let attributes = FieldAttributes::read(&field.attrs, &mut errors);
        let Some(ident) = &field.ident else { continue };
        if attributes.skip {
            continue;
        }
        let name = attributes.rename.unwrap_or_else(|| {
            let name = ident.unraw().to_string();
            container
                .rename_all
                .map_or_else(|| name.clone(), |rule| rule.apply(&name))
        });
        let required = !(is_option(&field.ty) || attributes.default || container.default);
        if let (true, Some(key)) = (required, &attributes.skip_serializing_if) {
            errors.push(serde_attributes::unsupported(
                key,
                "skip_serializing_if",
                "answers may leave the field out, but requests must have it, and one schema describes both; make the field optional with `Option<..>` or `#[serde(default)]`",
            ));
        }
        if properties.iter().any(|property| property.name == name) {
            errors.push(syn::Error::new_spanned(
                ident,
                format!("two fields have the JSON name `{name}`"),
            ));
        }
        properties.push(Property {
            name,
            ty: field.ty.clone(),
            required,
        });
    }

    if let Some(error) = errors.into_iter().reduce(|mut first, error| {
        first.combine(error);
        first
    }) {
        return Err(error);
    }
    Ok(Model {
        name: container
            .rename
            .unwrap_or_else(|| input.ident.unraw().to_string()),
        ident: input.ident,
        properties,
    })
}

impl Model {
    /// The `impl Schema`: `schema()` refers to the struct's name, and
    /// `definitions` defines that name as an object with one property per
    /// field, each asked for with `schema_of`, so that the named schemas of
    /// the fields are registered too.
    pub(crate) fn to_impl(&self) -> TokenStream {
        let ident = &self.ident;
        let name = &self.name;
        let properties = self.properties.iter().map(|property| {
            let method = if property.required {
                quote!(required)
            } else {
                quote!(optional)
            };
            let key = &property.name;
            let ty = &property.ty;
            quote!(.#method(#key, definitions.schema_of::<#ty>()))
        });
        quote! {
            #[automatically_derived]
            impl ::fastapi_rust::Schema for #ident {
                fn schema() -> ::fastapi_rust::JsonSchema {
                    ::fastapi_rust::JsonSchema::reference(#name)
                }

                fn definitions(definitions: &mut ::fastapi_rust::Definitions) {
                    definitions.define::<Self>(#name, |definitions| {
                        ::fastapi_rust::JsonSchema::Object(
                            ::fastapi_rust::ObjectSchema::new()
                                #(#properties)*
                        )
                    });
                }
            }
        }
    }
}

/// True when `ty` is spelled `Option<T>`, whatever the path before
/// `Option`: serde reads a missing `Option` field as `None`.
///
/// This is the test serde's own derive applies to a field's type (its
/// `is_option`): the last path segment is `Option`, with one type argument.
/// It reads the spelling, not the type, so an alias of `Option` is not
/// recognized; `#[serde(default)]` makes such a field optional for both.
fn is_option(ty: &Type) -> bool {
    let ty = match ty {
        Type::Group(group) => &group.elem,
        Type::Paren(paren) => &paren.elem,
        ty => ty,
    };
    let Type::Path(path) = ty else { return false };
    if path.qself.is_some() {
        return false;
    }
    let Some(segment) = path.path.segments.last() else {
        return false;
    };
    let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return false;
    };
    segment.ident == "Option"
        && arguments.args.len() == 1
        && matches!(arguments.args.first(), Some(GenericArgument::Type(_)))
}

/// The error for a type that is not a struct with named fields, at `cause`.
fn not_a_named_struct(cause: impl ToTokens, what: &str) -> syn::Error {
    syn::Error::new_spanned(
        cause,
        format!(
            "`#[derive(Schema)]` supports structs with named fields only, not {what}; write the `impl Schema` by hand"
        ),
    )
}

mod serde_attributes;

#[cfg(test)]
mod tests;

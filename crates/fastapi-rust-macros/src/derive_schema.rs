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
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, GenericArgument, Ident, PathArguments, Type};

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
    /// The component name: the struct's name.
    name: String,
    properties: Vec<Property>,
}

/// One field, as the JSON object has it.
struct Property {
    /// The JSON key.
    name: String,
    ty: Type,
    /// False when serde accepts an object without this key.
    required: bool,
}

/// Reads the struct of `input`.
///
/// # Errors
///
/// Every reason the schema cannot be derived, combined into one error, in
/// source order: generic parameters, then the shape of the type (an enum, a
/// union, a tuple or unit struct), then each `serde` attribute.
pub(crate) fn parse(input: TokenStream) -> syn::Result<Model> {
    let input: DeriveInput = syn::parse2(input)?;
    let mut errors = Errors::default();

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

    for attribute in serde_attributes(&input.attrs) {
        errors.push(serde_not_read(attribute));
    }

    let mut properties = Vec::new();
    for field in fields.iter().flat_map(|fields| &fields.named) {
        for attribute in serde_attributes(&field.attrs) {
            errors.push(serde_not_read(attribute));
        }
        let Some(ident) = &field.ident else { continue };
        properties.push(Property {
            name: ident.unraw().to_string(),
            ty: field.ty.clone(),
            required: !is_option(&field.ty),
        });
    }

    errors.finish()?;
    Ok(Model {
        name: input.ident.unraw().to_string(),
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

fn serde_not_read(attribute: &syn::Attribute) -> syn::Error {
    syn::Error::new(
        attribute.span(),
        "`#[derive(Schema)]` does not read `serde` attributes yet",
    )
}

/// The `#[serde(...)]` attributes among `attributes`.
fn serde_attributes(attributes: &[syn::Attribute]) -> impl Iterator<Item = &syn::Attribute> {
    attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("serde"))
}

/// Errors gathered so that all of them are reported at once.
#[derive(Default)]
struct Errors(Option<syn::Error>);

impl Errors {
    fn push(&mut self, error: syn::Error) {
        match &mut self.0 {
            Some(first) => first.combine(error),
            None => self.0 = Some(error),
        }
    }

    fn finish(self) -> syn::Result<()> {
        self.0.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests;

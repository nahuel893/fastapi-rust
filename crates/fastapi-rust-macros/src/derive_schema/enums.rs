//! `#[derive(Schema)]` on an enum whose variants hold no data: the text each
//! one is, and the impls that read and publish it.

use proc_macro2::{Ident, TokenStream};
use quote::quote;
use syn::ext::IdentExt;
use syn::{DataEnum, Fields};

use super::mentions_deprecated;
use super::serde_attributes::{ContainerAttributes, variant_rename};

/// One variant, as JSON and parameters have it.
pub(super) struct Variant {
    pub(super) name: String,
    ident: Ident,
}

/// The variants of the enum `ident`, pushing an error for each reason it
/// cannot be derived, and whether one of them mentions `deprecated`.
pub(super) fn read(
    ident: &Ident,
    data: &DataEnum,
    container: &ContainerAttributes,
    errors: &mut Vec<syn::Error>,
) -> (Vec<Variant>, bool) {
    if data.variants.is_empty() {
        errors.push(syn::Error::new_spanned(
            ident,
            "`#[derive(Schema)]` does not support an enum without variants: no value could be sent",
        ));
    }
    let mut deprecated = false;
    let mut variants: Vec<Variant> = Vec::new();
    for variant in &data.variants {
        deprecated |= mentions_deprecated(&variant.attrs);
        let rename = variant_rename(&variant.attrs, errors);
        if !matches!(variant.fields, Fields::Unit) {
            errors.push(syn::Error::new_spanned(
                &variant.fields,
                "`#[derive(Schema)]` supports enums whose variants hold no data only; write the `impl Schema` by hand",
            ));
        }
        let name = rename.unwrap_or_else(|| {
            let name = variant.ident.unraw().to_string();
            match container.rename_all {
                Some(rule) => rule.apply_to_variant(&name),
                None => name,
            }
        });
        if variants.iter().any(|other| other.name == name) {
            errors.push(syn::Error::new_spanned(
                &variant.ident,
                format!("two variants have the JSON name `{name}`"),
            ));
        }
        variants.push(Variant {
            name,
            ident: variant.ident.clone(),
        });
    }
    (variants, deprecated)
}

/// The impls of the enum `ident`, published as `name`: `Schema`, `FromParam`,
/// and the conversion to JSON that a default needs.
pub(super) fn to_impls(
    ident: &Ident,
    name: &str,
    variants: &[Variant],
    allow: Option<&TokenStream>,
) -> TokenStream {
    let names: Vec<&str> = variants.iter().map(|variant| &*variant.name).collect();
    let idents: Vec<&Ident> = variants.iter().map(|variant| &variant.ident).collect();
    quote! {
        #[automatically_derived]
        #allow
        impl ::fastapi_rust::Schema for #ident {
            fn schema() -> ::fastapi_rust::JsonSchema {
                ::fastapi_rust::JsonSchema::reference(#name)
            }

            fn definitions(definitions: &mut ::fastapi_rust::Definitions) {
                definitions.define::<Self>(#name, |_| {
                    ::fastapi_rust::JsonSchema::string_enum([#(#names),*])
                });
            }
        }

        #[automatically_derived]
        #allow
        impl ::fastapi_rust::FromParam for #ident {
            fn from_param(
                text: &str,
            ) -> ::core::result::Result<Self, ::fastapi_rust::ParamError> {
                match text {
                    #(#names => ::core::result::Result::Ok(Self::#idents),)*
                    _ => ::core::result::Result::Err(
                        ::fastapi_rust::ParamError::one_of([#(#names),*]),
                    ),
                }
            }
        }

        #[automatically_derived]
        #allow
        impl ::core::convert::From<#ident> for ::fastapi_rust::__private::Value {
            fn from(value: #ident) -> Self {
                Self::from(match value {
                    #(#ident::#idents => #names,)*
                })
            }
        }
    }
}
